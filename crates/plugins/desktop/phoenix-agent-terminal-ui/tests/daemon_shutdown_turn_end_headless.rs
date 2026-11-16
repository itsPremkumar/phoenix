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
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use phoenix_agent_terminal_ui::interactive::{
    run_interactive, HeadlessPlan, HeadlessStep, InteractiveOptions, ModelSelection,
    SessionSelection, UiMode,
};
use serde_json::{json, Value};

const BANNER_WAIT_MS: u64 = 10_000;
const ACCEPT_WAIT_MS: u64 = 5_000;

struct FirstGeneration {
    listener: UnixListener,
}

impl FirstGeneration {
    fn bind(socket: &Path) -> Self {
        let listener = UnixListener::bind(socket)
            .unwrap_or_else(|error| panic!("bind {} failed: {error}", socket.display()));
        listener
            .set_nonblocking(true)
            .expect("nonblocking mock listener");
        FirstGeneration { listener }
    }

    fn serve(self, socket: &Path) {
        let stream = accept(&self.listener, "the first daemon never saw the client");
        let mut writer = stream.try_clone().expect("clone first daemon socket");
        let mut reader = BufReader::new(stream);
        write_json(&mut writer, &daemon_hello(None));
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let Ok(envelope) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let id = envelope.get("id").and_then(Value::as_str).unwrap_or("");
            let command = envelope.get("command").cloned().unwrap_or(Value::Null);
            let command_type = command
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            match command_type.as_str() {
                "create" => {
                    write_json(
                        &mut writer,
                        &json!({
                            "type": "response",
                            "id": id,
                            "command": "create",
                            "success": true,
                            "data": {
                                "activeSessionId": "s1",
                                "id": "s1",
                                "sessionId": "sess-1",
                                "sessionFile": "/tmp/sess-1.jsonl",
                            },
                        }),
                    );
                }
                "attach" => {
                    write_json(&mut writer, &attach_data(id));
                }
                "prompt" => {
                    write_json(&mut writer, &success_response(id, "prompt"));
                    let question = command
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    write_session_event(&mut writer, &json!({ "type": "turn_start" }));
                    write_session_event(
                        &mut writer,
                        &json!({
                            "type": "message_start",
                            "message": { "role": "user", "content": question },
                        }),
                    );
                    write_session_event(
                        &mut writer,
                        &json!({
                            "type": "message_start",
                            "message": {
                                "role": "assistant",
                                "content": [{ "type": "text", "text": "" }],
                                "assistantMessageEvent": { "type": "start" },
                            },
                        }),
                    );
                    write_session_event(
                        &mut writer,
                        &json!({
                            "type": "message_update",
                            "message": {
                                "role": "assistant",
                                "content": [
                                    { "type": "text", "text": "the streamed answer" },
                                ],
                            },
                            "assistantMessageEvent": {
                                "type": "text_delta",
                                "delta": "the streamed answer",
                            },
                        }),
                    );
                    write_session_event(
                        &mut writer,
                        &json!({
                            "type": "message_end",
                            "message": {
                                "role": "assistant",
                                "stopReason": "stop",
                                "content": [
                                    { "type": "text", "text": "the streamed answer" },
                                ],
                            },
                        }),
                    );
                    write_session_event(&mut writer, &json!({ "type": "turn_end" }));
                    write_json(
                        &mut writer,
                        &json!({ "type": "daemon_closing", "reason": "shutdown" }),
                    );
                    break;
                }
                _ => write_json(&mut writer, &success_response(id, &command_type)),
            }
        }
        drop(writer);
        drop(reader);
        drop(self.listener);
        std::fs::remove_file(socket).expect("free the socket path for the successor");
    }
}

struct SuccessorDaemon {
    listener: UnixListener,
    attach_requests: Arc<Mutex<Vec<Value>>>,
    app_version: String,
}

impl SuccessorDaemon {
    fn bind(socket: &Path, app_version: String, attach_requests: Arc<Mutex<Vec<Value>>>) -> Self {
        let listener = UnixListener::bind(socket)
            .unwrap_or_else(|error| panic!("bind successor {} failed: {error}", socket.display()));
        listener
            .set_nonblocking(true)
            .expect("nonblocking mock listener");
        SuccessorDaemon {
            listener,
            attach_requests,
            app_version,
        }
    }

    fn serve(self) {
        let stream = accept(
            &self.listener,
            "the successor never saw the client — the loop stalled inside the post-turn refresh past the accept bound",
        );
        let mut writer = stream.try_clone().expect("clone successor socket");
        let mut reader = BufReader::new(stream);
        write_json(&mut writer, &daemon_hello(Some(&self.app_version)));
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let Ok(envelope) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let id = envelope.get("id").and_then(Value::as_str).unwrap_or("");
            let command = envelope.get("command").cloned().unwrap_or(Value::Null);
            let command_type = command
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            match command_type.as_str() {
                "attach" => {
                    self.attach_requests.lock().unwrap().push(command);
                    write_json(&mut writer, &attach_data(id));
                }
                _ => write_json(&mut writer, &success_response(id, &command_type)),
            }
        }
    }
}

fn accept(listener: &UnixListener, what: &str) -> UnixStream {
    let deadline = std::time::Instant::now() + Duration::from_millis(ACCEPT_WAIT_MS);
    loop {
        match listener.accept() {
            Ok((stream, _)) => return stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{what}: the accept window expired"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("{what}: accept failed: {error}"),
        }
    }
}

fn daemon_hello(app_version: Option<&str>) -> Value {
    let mut hello = json!({
        "type": "daemon_hello",
        "protocol": { "name": "prime-agent.daemon", "version": 7 },
        "serverCapabilities": [],
        "clientId": "mock",
    });
    if let Some(app_version) = app_version {
        hello["appVersion"] = json!(app_version);
    }
    hello
}

fn success_response(id: &str, command: &str) -> Value {
    json!({
        "type": "response",
        "id": id,
        "command": command,
        "success": true,
        "data": {},
    })
}

fn write_session_event(writer: &mut UnixStream, event: &Value) {
    write_json(
        writer,
        &json!({
            "type": "session_event",
            "activeSessionId": "s1",
            "event": event,
        }),
    );
}

fn write_json(writer: &mut UnixStream, value: &Value) {
    let mut line = serde_json::to_string(value).expect("serialize mock frame");
    line.push('\n');
    writer.write_all(line.as_bytes()).expect("write mock frame");
    writer.flush().expect("flush mock frame");
}

fn attach_data(id: &str) -> Value {
    json!({
        "type": "response",
        "id": id,
        "command": "attach",
        "success": true,
        "data": {
            "protocol": { "name": "prime-agent.daemon", "version": 7 },
            "activeSessionId": "s1",
            "snapshot": {
                "activeSessionId": "s1",
                "summary": { "id": "s1", "cwd": "/tmp" },
                "state": {
                    "activeSessionId": "s1",
                    "cwd": "/tmp",
                    "sessionId": "sess-1",
                    "sessionName": "restart session",
                    "model": null,
                    "isStreaming": false,
                    "isCompacting": false,
                    "sessionActions": { "queuedCount": 0, "steering": [], "followUps": [] },
                },
                "messages": [],
                "lastEventSequence": 0,
                "lastEventCursor": null,
            },
            "client": { "id": "mock", "capabilities": [] },
            "lastEventSequence": 0,
            "lastEventCursor": null,
        },
    })
}

fn enter() -> KeyEvent {
    KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)
}

fn options_with_session(socket: PathBuf, session: SessionSelection) -> InteractiveOptions {
    InteractiveOptions {
        models: None,
        socket_path: socket,
        cwd: PathBuf::from("/tmp"),
        session_dir: None,
        script_path: None,
        model_selection: ModelSelection::default(),
        model_catalog: Vec::new(),
        model_configured_providers: std::collections::HashSet::default(),
        model_recent_models: Vec::new(),
        default_thinking_level: None,
        no_session: false,
        session,
        initial_message: None,
        show_images: true,
        fullscreen_mouse: false,
        theme: "prime".to_string(),
        code_block_indent: "  ".to_string(),
        tree_filter_mode: String::new(),
        branch_summary_skip_prompt: false,
        version: "0.0.0".to_string(),
        onboarding: None,
        telemetry_disabled: None,
        client_auth: None,
        traces: None,
        provider_auth: None,
        update_commands: None,
        telemetry: None,
        keybindings: phoenix_agent_terminal_ui::keybindings::KeybindingsManager::new(),
        session_rlm_depth: None,
        prompt_stash: Arc::default(),
        session_has_children: false,
        restore_dock_focus: false,
        client_settings: None,
    }
}

#[test]
fn a_turn_settling_with_the_shutdown_does_not_stall_the_recovery() {
    std::env::remove_var("TMUX");
    let dir = tempfile::TempDir::new().expect("temp dir");
    let socket = dir.path().join("tui.sock");
    let first = FirstGeneration::bind(&socket);
    let attach_requests = Arc::new(Mutex::new(Vec::new()));
    let recorder = Arc::clone(&attach_requests);
    let successor_socket = socket.clone();
    let successor_version = env!("CARGO_PKG_VERSION").to_string();
    let handle = std::thread::spawn(move || {
        first.serve(&successor_socket);
        let successor = SuccessorDaemon::bind(&successor_socket, successor_version, recorder);
        successor.serve();
    });

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let plan = HeadlessPlan {
        steps: vec![
            HeadlessStep::Type("hello".to_string()),
            HeadlessStep::Key(enter()),
            HeadlessStep::WaitRender {
                needle: "Daemon restarted (v".to_string(),
                timeout_ms: BANNER_WAIT_MS,
            },
            HeadlessStep::WaitMs(200),
        ],
        width: 100,
        height: 40,
    };
    let options = options_with_session(socket, SessionSelection::New);
    let outcome = runtime.block_on(run_interactive(options, UiMode::Headless(plan)));
    handle
        .join()
        .expect("the mock daemon thread serves the stop-and-restart");
    let outcome = outcome.expect("the recovered run returns normally");
    let all = outcome.frames.join("\n");

    assert!(
        all.contains("the Prime Agent daemon shut down; waiting for it to come back"),
        "the shutdown recovery armed at the notice:\n{all}"
    );
    let equal_banner = format!(
        "Daemon restarted (v{}) - reconnected",
        env!("CARGO_PKG_VERSION")
    );
    assert!(
        all.contains(&equal_banner),
        "the version-honest banner for the equal-version successor:\n{all}"
    );
    assert!(
        !all.contains("the daemon connection closed — reconnecting"),
        "the announced closing must not fall back to the hiccup loop:\n{all}"
    );
    assert!(
        !all.contains("reconnected to the daemon"),
        "the hiccup loop's recovery row must not appear:\n{all}"
    );
    let requests = attach_requests.lock().unwrap().clone();
    let attached_by_durable_id = requests
        .iter()
        .any(|request| request.get("activeSessionId").and_then(Value::as_str) == Some("sess-1"));
    assert!(
        attached_by_durable_id,
        "the reattach reached the successor by durable id: {requests:?}"
    );
    assert!(
        !all.contains("The Prime Agent daemon shut down while this window was attached"),
        "the expiry row must not appear when the daemon came back:\n{all}"
    );
}
