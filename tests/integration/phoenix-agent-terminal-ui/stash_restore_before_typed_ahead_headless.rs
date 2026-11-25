#![cfg(unix)]
#![allow(clippy::too_many_lines, clippy::large_futures)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use phoenix_agent_terminal_ui::interactive::{
    run_interactive, HeadlessPlan, HeadlessStep, InteractiveOptions, ModelSelection,
    SessionSelection, UiMode,
};
use serde_json::{json, Value};

const REOPEN_ATTACH_STALL_MS: u64 = 1_500;

fn ctrl_d() -> KeyEvent {
    KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)
}

fn ctrl_q() -> KeyEvent {
    KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)
}

struct MockSupervisor {
    listener: UnixListener,
}

impl MockSupervisor {
    fn bind(socket: &std::path::Path) -> Self {
        MockSupervisor {
            listener: UnixListener::bind(socket).expect("bind mock socket"),
        }
    }

    fn serve(self) {
        let (first, _) = self.listener.accept().expect("accept first");
        serve_connection(first, false);
        let (second, _) = self.listener.accept().expect("accept second");
        serve_connection(second, true);
    }
}

fn serve_connection(stream: UnixStream, stall_attach: bool) {
    let write_stream = stream.try_clone().expect("clone mock socket");
    let mut writer = write_stream;
    let mut reader = BufReader::new(stream);

    let hello = json!({
        "type": "daemon_hello",
        "protocol": { "name": "phoenix-agent.daemon", "version": 7 },
        "serverCapabilities": ["kernel_bash_activity"],
        "clientId": "mock",
    });
    write_json(&mut writer, &hello);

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
                if stall_attach {
                    std::thread::sleep(std::time::Duration::from_millis(REOPEN_ATTACH_STALL_MS));
                }
                write_json(&mut writer, &attach_data(id));
            }
            "heartbeats_list" => {
                write_json(
                    &mut writer,
                    &json!({
                        "type": "response",
                        "id": id,
                        "command": "heartbeats_list",
                        "success": true,
                        "data": { "heartbeats": [] },
                    }),
                );
            }
            "list_kernel_bash" => {
                write_json(
                    &mut writer,
                    &json!({
                        "type": "response",
                        "id": id,
                        "command": "list_kernel_bash",
                        "success": true,
                        "data": { "activities": [] },
                    }),
                );
            }
            "get_session_stats" => {
                write_json(
                    &mut writer,
                    &json!({
                        "type": "response",
                        "id": id,
                        "command": "get_session_stats",
                        "success": true,
                        "data": {
                            "contextUsage": { "tokens": 1200, "contextWindow": 200_000 },
                            "cost": 0.01,
                        },
                    }),
                );
            }
            _ => {
                write_json(
                    &mut writer,
                    &json!({
                        "type": "response",
                        "id": id,
                        "command": command_type,
                        "success": true,
                        "data": {},
                    }),
                );
            }
        }
    }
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
            "protocol": { "name": "phoenix-agent.daemon", "version": 7 },
            "activeSessionId": "s1",
            "snapshot": {
                "activeSessionId": "s1",
                "summary": { "id": "s1", "cwd": "/tmp" },
                "state": {
                    "activeSessionId": "s1",
                    "cwd": "/tmp",
                    "sessionId": "sess-1",
                    "sessionName": "stash reopen probe",
                    "model": "faux-1",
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

fn options(
    socket: PathBuf,
    keybindings: phoenix_agent_terminal_ui::keybindings::KeybindingsManager,
) -> InteractiveOptions {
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
        session: SessionSelection::Attach("s1".to_string()),
        initial_message: None,
        show_images: true,
        fullscreen_mouse: true,
        theme: "phoenix".to_string(),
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
        keybindings,
        session_rlm_depth: None,
        prompt_stash: std::sync::Arc::default(),
        session_has_children: false,
        restore_dock_focus: false,
        client_settings: None,
    }
}

#[test]
fn the_reopen_restores_the_stash_before_the_queued_exit_key_evaluates() {
    std::env::remove_var("TMUX");
    let dir = tempfile::TempDir::new().expect("temp dir");
    let socket = dir.path().join("tui.sock");
    let supervisor = MockSupervisor::bind(&socket);
    let handle = std::thread::spawn(move || supervisor.serve());

    let stash: std::sync::Arc<
        std::sync::Mutex<phoenix_agent_terminal_ui::prompt_stash::PromptStashStore>,
    > = std::sync::Arc::default();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let mut first = options(socket.clone(), agents_view_exit_bindings());
    first.prompt_stash = std::sync::Arc::clone(&stash);
    let first_plan = HeadlessPlan {
        steps: vec![
            HeadlessStep::Type("the stashed draft".to_string()),
            HeadlessStep::Key(ctrl_q()),
        ],
        width: 100,
        height: 30,
    };
    let first_outcome = runtime
        .block_on(run_interactive(first, UiMode::Headless(first_plan)))
        .expect("first interactive run");

    let mut second = options(
        socket,
        phoenix_agent_terminal_ui::keybindings::KeybindingsManager::new(),
    );
    second.prompt_stash = std::sync::Arc::clone(&stash);
    let second_plan = HeadlessPlan {
        steps: vec![
            HeadlessStep::Key(ctrl_d()),
            HeadlessStep::WaitRender {
                needle: "the stashed draft".to_string(),
                timeout_ms: 8_000,
            },
            HeadlessStep::WaitRender {
                needle: "Restored stashed prompt".to_string(),
                timeout_ms: 8_000,
            },
        ],
        width: 100,
        height: 30,
    };
    let second_outcome = runtime
        .block_on(run_interactive(second, UiMode::Headless(second_plan)))
        .expect("second interactive run");
    handle.join().expect("mock supervisor finished");

    let frames = second_outcome.frames.join("\n");
    assert!(
        frames.contains("the stashed draft"),
        "the stashed draft must return to the reopened editor before any \
         queued input dispatches; frames:\n{frames}"
    );
    assert!(
        frames.contains("Restored stashed prompt"),
        "the restore notice must land with the restored draft; frames:\n{frames}"
    );
    assert!(
        !second_outcome.frames.is_empty(),
        "the run exited during the stalled reopen instead of restoring the draft"
    );
    assert!(
        first_outcome.return_to_agents_view,
        "the first run must hand off to the agents view so its draft \
         auto-stashes as the restore-on-open head"
    );
}

fn agents_view_exit_bindings() -> phoenix_agent_terminal_ui::keybindings::KeybindingsManager {
    use std::collections::BTreeMap;
    let config = [("app.session.resume".to_string(), vec!["ctrl+q".to_string()])]
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    phoenix_agent_terminal_ui::keybindings::KeybindingsManager::with_user_bindings(config)
}
