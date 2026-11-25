#![cfg(unix)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::struct_excessive_bools, clippy::fn_params_excessive_bools)]
#![allow(clippy::large_futures)]
#![allow(clippy::unnecessary_wraps)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use phoenix_agent_terminal_ui::agents_view::{
    AgentsHeadlessPlan, AgentsStep, AgentsViewOptions, AgentsViewUiMode,
};
use phoenix_agent_terminal_ui::interactive::SessionSelection;
use serde_json::{json, Value};

const CATALOG_ANSWER_DELAY_MS: u64 = 2000;

enum CatalogAnswer {
    Lagged,
    Never,
}

struct MockSupervisor {
    listener: UnixListener,
    answer: CatalogAnswer,
}

impl MockSupervisor {
    fn bind(socket: &std::path::Path, answer: CatalogAnswer) -> Self {
        MockSupervisor {
            listener: UnixListener::bind(socket).expect("bind mock socket"),
            answer,
        }
    }

    fn serve(self) {
        let (stream, _) = self.listener.accept().expect("accept view connection");
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .expect("read timeout");
        let write_stream = stream.try_clone().expect("clone socket");
        let mut writer = write_stream;
        let mut reader = BufReader::new(stream);
        let hello = json!({
            "type": "daemon_hello",
            "protocol": { "name": "phoenix-agent.daemon", "version": 7 },
            "serverCapabilities": [],
        });
        if !write_line(&mut writer, &hello) {
            return;
        }
        loop {
            let Some(line) = read_line(&mut reader) else {
                return;
            };
            let Ok(envelope) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let id = envelope
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let command = envelope.get("command").cloned().unwrap_or(Value::Null);
            let command_type = command
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match command_type {
                "roster_subscribe" => {
                    let roster = vec![json!({
                        "agentId": "s1",
                        "status": "idle",
                        "summary": {
                            "sessionId": "s1",
                            "lifecycle": "live",
                            "activeSessionId": "s1-live",
                            "sessionFile": "/tmp/s1.jsonl",
                            "runtimeKind": "top-level",
                            "sessionName": "live one",
                            "messageCount": 2,
                            "rlmDepth": 0,
                        },
                    })];
                    if !respond(
                        &mut writer,
                        id,
                        "roster_subscribe",
                        &json!({ "roster": roster }),
                    ) {
                        return;
                    }
                }
                "list_saved_sessions" => match self.answer {
                    CatalogAnswer::Lagged => {
                        std::thread::sleep(Duration::from_millis(CATALOG_ANSWER_DELAY_MS));
                        if !respond(
                            &mut writer,
                            id,
                            "list_saved_sessions",
                            &json!({ "sessions": saved_catalog() }),
                        ) {
                            return;
                        }
                    }
                    CatalogAnswer::Never => {}
                },
                "roster_unsubscribe" => {
                    let _ = respond(&mut writer, id, "roster_unsubscribe", &Value::Null);
                    return;
                }
                other => {
                    if !respond_failure(&mut writer, id, other, "not handled by the mock") {
                        return;
                    }
                }
            }
        }
    }
}

fn saved_catalog() -> Vec<Value> {
    vec![
        saved_catalog_row("/tmp/sessions/s2.jsonl", "s2", "carried one"),
        saved_catalog_row("/tmp/sessions/s3.jsonl", "s3", "carried two"),
    ]
}

fn saved_catalog_row(path: &str, id: &str, name: &str) -> Value {
    json!({
        "path": path,
        "id": id,
        "cwd": "/tmp",
        "rlmDepth": 0,
        "created": "2024-01-01T00:00:00.000Z",
        "modified": "2024-01-01T00:00:00.000Z",
        "messageCount": 3,
        "name": name,
    })
}

fn write_line(writer: &mut UnixStream, value: &Value) -> bool {
    let Ok(mut line) = serde_json::to_string(value) else {
        return false;
    };
    line.push('\n');
    writer.write_all(line.as_bytes()).is_ok() && writer.flush().is_ok()
}

fn respond(writer: &mut UnixStream, id: &str, command: &str, data: &Value) -> bool {
    write_line(
        writer,
        &json!({
            "id": id,
            "type": "response",
            "command": command,
            "success": true,
            "data": data,
        }),
    )
}

fn respond_failure(writer: &mut UnixStream, id: &str, command: &str, error: &str) -> bool {
    write_line(
        writer,
        &json!({
            "id": id,
            "type": "response",
            "command": command,
            "success": false,
            "error": error,
        }),
    )
}

fn read_line(reader: &mut BufReader<UnixStream>) -> Option<String> {
    const QUIET_WINDOW_MS: u32 = 90;
    let mut quiet_windows: u32 = 0;
    let mut line = String::new();
    loop {
        match reader.read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) if line.trim().is_empty() => {
                line.clear();
            }
            Ok(_) => return Some(line),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                quiet_windows += 1;
                if quiet_windows >= QUIET_WINDOW_MS {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
                line.clear();
            }
            Err(_) => return None,
        }
    }
}

fn view_options(socket: &std::path::Path) -> AgentsViewOptions {
    AgentsViewOptions {
        socket_path: socket.to_path_buf(),
        cwd: PathBuf::from("/tmp"),
        session_dir: Some(PathBuf::from("/tmp/sessions")),
        theme: "phoenix".to_string(),
        version: "0.0.0".to_string(),
        anchor_session_id: None,
        scope: None,
        query: None,
        expanded_ancestors: Vec::new(),
        selected_row_identity: None,
        selected_key: None,
        status_message: None,
        keybindings: phoenix_agent_terminal_ui::keybindings::KeybindingsManager::new(),
        show_hardware_cursor: false,
        incident_notice_state: None,
        create_config: serde_json::json!({}),
    }
}

#[tokio::test]
async fn the_render_barrier_holds_until_the_catalog_row_renders() {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let socket = dir.path().join("agents-view.sock");
    let mock = MockSupervisor::bind(&socket, CatalogAnswer::Lagged);
    let server = std::thread::spawn(move || mock.serve());

    let plan = AgentsHeadlessPlan {
        steps: vec![
            AgentsStep::Type("carried".to_string()),
            AgentsStep::WaitRender {
                needle: "carried one".to_string(),
                timeout_ms: 10_000,
            },
            AgentsStep::Key("enter".to_string()),
        ],
        width: 120,
        height: 36,
    };
    let outcome = phoenix_agent_terminal_ui::agents_view::run_agents_view(
        view_options(&socket),
        AgentsViewUiMode::Headless(plan),
        None,
    )
    .await
    .expect("the agents view run")
    .outcome;

    assert!(
        outcome
            .frames
            .last()
            .is_some_and(|frame| frame.contains("carried one")),
        "the run ended on the arrived-catalog frame, never a pre-arrival one:\n{:?}",
        outcome.frames.last()
    );
    assert_eq!(
        outcome.selection,
        Some(SessionSelection::Resume(PathBuf::from(
            "/tmp/sessions/s2.jsonl"
        ))),
        "the Enter behind the barrier opened the catalog's ranked hit"
    );

    tokio::time::sleep(Duration::from_millis(250)).await;
    let _ = server.join();
}

#[tokio::test]
async fn the_barrier_deadline_pops_the_hold_and_the_plan_proceeds() {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let socket = dir.path().join("agents-view.sock");
    let mock = MockSupervisor::bind(&socket, CatalogAnswer::Never);
    let server = std::thread::spawn(move || mock.serve());

    let plan = AgentsHeadlessPlan {
        steps: vec![
            AgentsStep::WaitRender {
                needle: "carried one".to_string(),
                timeout_ms: 500,
            },
            AgentsStep::WaitSettle { timeout_ms: 300 },
            AgentsStep::Key("enter".to_string()),
        ],
        width: 120,
        height: 36,
    };
    let started = Instant::now();
    let outcome = phoenix_agent_terminal_ui::agents_view::run_agents_view(
        view_options(&socket),
        AgentsViewUiMode::Headless(plan),
        None,
    )
    .await
    .expect("the agents view run")
    .outcome;

    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the deadline popped the hold in bounded time: {:?}",
        started.elapsed()
    );
    let frames_text = outcome.frames.join("\n");
    assert!(
        frames_text.contains("timed out waiting for the headless render condition"),
        "the deadline's pop reports the wait that never satisfied: {frames_text}"
    );
    assert!(
        !frames_text.contains("carried one"),
        "the never-landing needle never renders: {frames_text}"
    );
    assert_eq!(
        outcome.selection,
        Some(SessionSelection::Attach("s1-live".to_string())),
        "the plan proceeded past the popped hold: the Enter opened the roster's default row"
    );

    tokio::time::sleep(Duration::from_millis(250)).await;
    let _ = server.join();
}
