//! Proves that the Windows scheduled-task action Phoenix registers really runs.
//!
//! The action is built from paths that routinely contain spaces — a Windows account
//! name, a program directory, an application-data directory — and Task Scheduler
//! parses the action string itself. A rendering that looks right and a task that
//! never starts are indistinguishable from the outside, so the action is registered
//! here, run, and the result is read back.
//!
//! Registering a task is a machine-level side effect, so the test only runs when
//! `PHOENIX_SCHEDULED_TASK_TESTS=1` is set. Everything it creates is removed again,
//! including the task itself.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phoenix_config::RestartPolicy;
use phoenix_supervisor::service::{windows_task_command, windows_task_launcher, ServiceSpec};

/// Whether the operator asked for this test to run.
fn enabled() -> bool {
    std::env::var("PHOENIX_SCHEDULED_TASK_TESTS")
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
}

/// A directory the test can write into.
///
/// The system temporary root is not writable on every machine, so the build
/// directory is used as the fallback.
fn temporary_directory() -> tempfile::TempDir {
    let mut candidates = vec![std::env::temp_dir()];
    if let Ok(executable) = std::env::current_exe() {
        if let Some(target) = executable
            .parent()
            .and_then(|deps| deps.parent())
            .and_then(|profile| profile.parent())
        {
            candidates.push(target.to_path_buf());
        }
    }
    let mut failure = None;
    for candidate in candidates {
        match tempfile::Builder::new()
            .prefix("phoenix-task")
            .tempdir_in(&candidate)
        {
            Ok(directory) => return directory,
            Err(error) => failure = Some(error),
        }
    }
    panic!(
        "no temporary directory could be created: {}",
        failure.expect("a failure to report")
    );
}

/// The script the launcher runs. It records what the action actually gave it.
fn write_probe(script: &Path, marker: &Path) {
    let body = format!(
        "@echo off\r\necho CONFIG=%PHOENIX_CONFIG%> \"{}\"\r\necho CWD=%CD%>> \"{}\"\r\n",
        marker.display(),
        marker.display()
    );
    std::fs::write(script, body).expect("write the probe script");
}

/// Run a tool and report whether it succeeded.
fn tool(program: &str, arguments: &[&str]) -> bool {
    std::process::Command::new(program)
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Register a task, reporting what Task Scheduler said.
fn register(task: &str, action: &str) -> std::process::Output {
    std::process::Command::new("schtasks")
        .args([
            "/Create", "/TN", task, "/TR", action, "/SC", "MINUTE", "/MO", "1", "/RL", "LIMITED",
            "/F",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("schtasks")
}

/// Wait for the probe to write its marker.
fn wait_for_marker(marker: &Path) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if let Ok(contents) = std::fs::read_to_string(marker) {
            if !contents.trim().is_empty() {
                return Some(contents);
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    None
}

#[test]
fn the_registered_action_runs_the_program_in_the_pinned_workspace() {
    if !cfg!(windows) || !enabled() {
        eprintln!("skipped: set PHOENIX_SCHEDULED_TASK_TESTS=1 to run it");
        return;
    }

    let directory = temporary_directory();
    let workspace = directory.path().join("workspace with spaces");
    std::fs::create_dir_all(&workspace).expect("the workspace");
    let script = directory.path().join("probe with spaces.cmd");
    let marker = directory.path().join("marker.txt");
    let config = directory.path().join("phoenix config.toml");
    std::fs::write(&config, "").expect("the config file");
    write_probe(&script, &marker);

    let launcher = directory.path().join("launcher with spaces.cmd");
    let spec = ServiceSpec {
        program: script.clone(),
        args: Vec::new(),
        working_dir: Some(workspace.clone()),
        environment: vec![("PHOENIX_CONFIG".to_string(), config.display().to_string())],
        restart_policy: RestartPolicy::Always,
        restart_seconds: 5,
        user: None,
        label: "com.phoenix.probe".to_string(),
        log_dir: None,
        launcher: Some(launcher.clone()),
    };
    std::fs::write(&launcher, windows_task_launcher(&spec)).expect("write the launcher");
    let action = windows_task_command(&spec);
    assert!(
        action.contains("launcher with spaces.cmd"),
        "the action must name the launcher: {action}"
    );

    let task = format!("com.phoenix.probe-{}", std::process::id());
    let created = register(&task, &action);
    if !created.status.success() {
        let message = format!(
            "{}{}",
            String::from_utf8_lossy(&created.stdout),
            String::from_utf8_lossy(&created.stderr)
        );
        let _ = tool("schtasks", &["/Delete", "/TN", &task, "/F"]);
        if message.contains("Access is denied") {
            // Task Scheduler refuses to register a task for a process that runs below
            // the medium integrity level, which is where a build tool's children land
            // on a locked-down machine. The rendering is still checked by the unit
            // tests; the registration itself needs an ordinary session.
            eprintln!("skipped: this process may not register a scheduled task: {message}");
            return;
        }
        panic!("the task could not be registered: {action}\n{message}");
    }

    let ran = tool("schtasks", &["/Run", "/TN", &task]);
    assert!(ran, "the task could not be started");

    let outcome = wait_for_marker(&marker);
    let _ = tool("schtasks", &["/Delete", "/TN", &task, "/F"]);
    let observed = outcome.expect("the registered action did not run");
    assert!(
        observed.contains("phoenix config.toml"),
        "the action must set the configuration: {observed}"
    );
    assert!(
        observed.contains("workspace with spaces"),
        "the action must run in the pinned workspace: {observed}"
    );
}

/// The action must not depend on the environment the installer happened to have.
#[test]
fn the_launcher_carries_the_workspace_and_the_configuration() {
    let spec = ServiceSpec {
        program: PathBuf::from(r"C:\phoenix\phoenix.exe"),
        args: vec!["service".to_string(), "ensure".to_string()],
        working_dir: Some(PathBuf::from(r"C:\phoenix workspace")),
        environment: vec![(
            "PHOENIX_CONFIG".to_string(),
            r"C:\phoenix workspace\phoenix.toml".to_string(),
        )],
        restart_policy: RestartPolicy::Always,
        restart_seconds: 5,
        user: None,
        label: "com.phoenix.watchdog".to_string(),
        log_dir: None,
        launcher: Some(PathBuf::from(r"C:\phoenix\service\launcher.cmd")),
    };
    let action = windows_task_command(&spec);
    assert_eq!(
        action, r#"cmd /d /c "C:\phoenix\service\launcher.cmd""#,
        "the action must be a single path Task Scheduler can store"
    );
    let launcher = windows_task_launcher(&spec);
    assert!(
        launcher.contains("set \"PHOENIX_CONFIG=C:\\phoenix workspace\\phoenix.toml\""),
        "the configuration must be pinned: {launcher}"
    );
    assert!(
        launcher.contains("cd /d \"C:\\phoenix workspace\""),
        "the workspace must be pinned: {launcher}"
    );
    assert!(
        launcher.contains("\"C:\\phoenix\\phoenix.exe\" service ensure"),
        "the launcher must run the installed program: {launcher}"
    );
}
