//! The supervisor's behaviour with a real child process.
//!
//! The child in these tests is the test binary itself, re-executed with an environment
//! variable that makes it fail or sleep. That is a real process that really exits with
//! a real exit code, which is the only way to know that the supervisor reacts to a
//! failure the way it claims to.

use std::path::PathBuf;
use std::time::Duration;

use phoenix_config::ServiceConfig;
use phoenix_supervisor::state::ServicePaths;
use phoenix_supervisor::{Supervisor, SupervisorConfig, SupervisorOutcome};
use tokio_util::sync::CancellationToken;

/// The environment variable that turns the test binary into a child.
const CHILD_MODE: &str = "PHOENIX_SUPERVISOR_TEST_CHILD";

/// The environment variable that names the port the child serves on.
const CHILD_PORT: &str = "PHOENIX_SUPERVISOR_TEST_PORT";

/// The child that fails or sleeps when the environment says so.
///
/// The test harness runs this test on its own, so it has to do nothing unless it is
/// deliberately re-executed as a child.
#[test]
fn child_process() {
    let mode = std::env::var(CHILD_MODE).unwrap_or_default();
    match mode.as_str() {
        "fail" => std::process::exit(3),
        "sleep" => {
            std::thread::sleep(Duration::from_secs(120));
        }
        "serve" => {
            // A server that answers for a while and then goes quiet: the shape of a
            // process that is alive but no longer able to do its job.
            let port: u16 = std::env::var(CHILD_PORT)
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            let listener = std::net::TcpListener::bind(("127.0.0.1", port)).ok();
            let mut answers = 0u32;
            if let Some(listener) = listener {
                for stream in listener.incoming() {
                    if answers > 2 {
                        break;
                    }
                    answers += 1;
                    let Ok(mut stream) = stream else { break };
                    use std::io::Write;
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\n{\"status\":\"ready\"}",
                    );
                }
            }
            // The process stays alive but stops answering.
            std::thread::sleep(Duration::from_secs(120));
        }
        _ => {}
    }
}

/// The program the supervisor starts in a test: this test binary.
fn child_program() -> PathBuf {
    std::env::current_exe().expect("the test binary is located")
}

/// The arguments that make the test binary run only the child.
fn child_arguments() -> Vec<String> {
    vec![
        "--exact".to_string(),
        "child_process".to_string(),
        "--nocapture".to_string(),
    ]
}

/// The supervisor configuration for a test.
fn supervisor_config(program: PathBuf, state_home: PathBuf, mode: &str) -> SupervisorConfig {
    let mut service = ServiceConfig::default();
    service.enabled = true;
    // The tests are about the loop, not about the waiting.
    service.backoff_base_ms = 10;
    service.backoff_max_ms = 50;
    service.health_check_interval_seconds = 1;
    service.health_check_failure_threshold = 2;
    service.max_restarts = 3;
    service.restart_window_seconds = 300;
    service.shutdown_grace_seconds = 2;
    SupervisorConfig {
        service,
        program,
        args: child_arguments(),
        env: vec![(CHILD_MODE.to_string(), mode.to_string())],
        current_dir: None,
        health_base_url: "http://127.0.0.1:1".to_string(),
        api_token: None,
        database_path: state_home.join("phoenix.db"),
        state_home,
    }
}

/// A state directory for a test.
fn a_state_home() -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let state_home = directory.path().join("state");
    let paths = ServicePaths::new(state_home.clone());
    paths
        .ensure_directories()
        .expect("the state directory is created");
    (directory, state_home)
}

#[tokio::test]
async fn a_server_that_cannot_be_started_is_reported_and_not_retried_forever() {
    let (_directory, state_home) = a_state_home();
    let mut supervisor = Supervisor::new(supervisor_config(
        PathBuf::from("this-program-does-not-exist-at-all"),
        state_home,
        "fail",
    ))
    .expect("the supervisor is built");

    let shutdown = CancellationToken::new();
    let outcome = supervisor.run(shutdown).await.expect("the supervisor runs");
    match &outcome {
        SupervisorOutcome::PolicyRefused { reason, .. } => {
            assert!(reason.contains("could not be started"), "{reason}");
        }
        other => assert!(
            false,
            "a missing program is reported, not retried: {other:?}"
        ),
    }
    assert_eq!(
        outcome.exit_code(),
        70,
        "the exit code says the service is unwell"
    );
}

#[tokio::test]
async fn a_server_that_fails_repeatedly_trips_the_crash_loop_bound() {
    let (_directory, state_home) = a_state_home();
    let mut supervisor = Supervisor::new(supervisor_config(child_program(), state_home, "fail"))
        .expect("the supervisor is built");

    let shutdown = CancellationToken::new();
    let outcome = supervisor.run(shutdown).await.expect("the supervisor runs");
    match &outcome {
        SupervisorOutcome::CrashLoop { crash_loop, starts } => {
            assert!(crash_loop.restarts_in_window >= 3, "{crash_loop:?}");
            assert!(*starts >= 3, "the server was started at least three times");
        }
        other => assert!(
            false,
            "a server that keeps failing is a crash loop: {other:?}"
        ),
    }
    assert_eq!(outcome.exit_code(), 70);
}

#[tokio::test]
async fn a_stop_request_stops_the_supervisor_and_its_server() {
    let (_directory, state_home) = a_state_home();
    let paths = ServicePaths::new(state_home.clone());
    let mut supervisor = Supervisor::new(supervisor_config(child_program(), state_home, "sleep"))
        .expect("the supervisor is built");

    let shutdown = CancellationToken::new();
    let request = paths.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800)).await;
        phoenix_supervisor::state::request_stop(&request).expect("the stop request is written");
    });

    let outcome = supervisor.run(shutdown).await.expect("the supervisor runs");
    assert!(
        matches!(outcome, SupervisorOutcome::Stopped { .. }),
        "the supervisor stops when it is asked to: {outcome:?}"
    );
    assert_eq!(outcome.exit_code(), 0);
    assert!(
        !paths.pid_file.exists(),
        "a stopped supervisor does not leave a pid file behind"
    );
}

#[tokio::test]
async fn a_server_that_stops_answering_is_restarted() {
    // The child serves three answers and then goes quiet. The supervisor notices, and
    // starts a fresh one.
    let (_directory, state_home) = a_state_home();
    let port = a_free_port();
    let mut config = supervisor_config(child_program(), state_home.clone(), "serve");
    config.env.push((CHILD_PORT.to_string(), port.to_string()));
    config.health_base_url = format!("http://127.0.0.1:{port}");
    config.service.health_check_interval_seconds = 1;
    config.service.health_check_failure_threshold = 2;
    config.service.startup_grace_seconds = 0;
    config.service.shutdown_grace_seconds = 1;
    config.service.max_restarts = 20;

    let mut supervisor = Supervisor::new(config).expect("the supervisor is built");
    let shutdown = CancellationToken::new();
    let token = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(25)).await;
        token.cancel();
    });

    let outcome = supervisor.run(shutdown).await.expect("the supervisor runs");
    // The supervisor was stopped by the test, not by a crash loop, so the outcome is a
    // clean stop. What matters is that the server was started more than once: the
    // first one stopped answering and was replaced.
    match outcome {
        SupervisorOutcome::Stopped { starts, .. } => {
            assert!(
                starts >= 2,
                "the server that stopped answering was replaced, starts: {starts}"
            );
        }
        other => assert!(false, "the supervisor stopped on its own: {other:?}"),
    }
}

/// A port that nothing is listening on.
fn a_free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port is available");
    let port = listener.local_addr().expect("the address is known").port();
    drop(listener);
    port
}

#[tokio::test]
async fn the_journal_records_what_happened() {
    let (_directory, state_home) = a_state_home();
    let mut supervisor = Supervisor::new(supervisor_config(
        child_program(),
        state_home.clone(),
        "fail",
    ))
    .expect("the supervisor is built");

    let shutdown = CancellationToken::new();
    let _ = supervisor.run(shutdown).await.expect("the supervisor runs");
    let journal =
        phoenix_supervisor::SupervisorJournal::load(&ServicePaths::new(state_home).journal_file);
    assert!(journal.journal.total_starts >= 3, "the starts are recorded");
    assert!(journal.journal.last_exit.is_some(), "the exit is recorded");
}
