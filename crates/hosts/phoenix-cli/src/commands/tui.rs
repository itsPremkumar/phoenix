//! `phoenix tui` — the terminal interface over the Phoenix agent runtime.
//!
//! A ratatui front-end with a scrollable transcript, a streaming assistant pane, a
//! composer, slash commands, an approval prompt and a status bar. A turn runs
//! through the same `AgentRunner` the exec pipeline uses, so the tool policy,
//! approvals and interruption behave identically.
//!
//! The presentation state — transcript rows, composer, themes, keymap, the diff
//! pane, and the rendering — lives in [`phoenix_tui::transcript`]; this module is
//! the host driver: composition, input, the event loop, and the session seam.
//! Every runtime interaction goes through the versioned
//! [`phoenix_tui_session::TuiSession`] contract implemented by
//! [`super::tui_adapter::TuiRuntimeAdapter`], so the driver never touches the
//! agent, the store, or the model router directly. The re-exports below keep
//! the historical `phoenix_cli::commands::tui` (and `server::tui`) paths
//! working.

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
#[cfg(unix)]
use crossterm::event::KeyModifiers;
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_tui::transcript::KeyAction;
use phoenix_tui_session::{TuiEventStream, TuiRunState, TuiSession, TuiStreamEvent};
use ratatui::DefaultTerminal;

pub use phoenix_tui::transcript::{App, Keymap, PendingApproval, Row, TerminalRestoreGuard, Theme};

/// Run the terminal interface.
///
/// The dispatch is async: the CLI drives every command on one multi-thread
/// runtime, so the interface and its turn tasks share it (a nested runtime
/// here would panic, and the interface loop must own the terminal from the
/// same context that spawns its turns).
pub async fn run() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    run_async(config).await
}

async fn run_async(config: Config) -> Result<()> {
    let mut session = super::tui_adapter::TuiRuntimeAdapter::build(&config).await?;
    let model = session.default_model().unwrap_or_else(|| "<none>".into());
    let mut app = App::new(model);
    app.set_known_models(session.known_models());
    app.configure(
        Some(&config.orchestrator.tui.theme),
        &config
            .orchestrator
            .tui
            .keymap
            .iter()
            .map(|(action, binding)| (action.clone(), binding.clone()))
            .collect::<Vec<_>>(),
    );
    let mut terminal = ratatui::init();
    let restore_terminal = TerminalRestoreGuard::new();
    let result = event_loop(&mut terminal, &mut app, &mut session).await;
    drop(restore_terminal);
    result
}

/// The driver-level command a key press resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyCommand {
    /// Interrupt the active turn, or quit when idle.
    CancelOrQuit,
    ToggleDiff,
    PageUp,
    PageDown,
    Home,
    End,
    /// Insert a line break in the composer.
    Newline,
    /// Send the composer (ignored while a turn runs).
    Send,
    Backspace,
    Insert(char),
    /// Unix only: suspend the process; the terminal is restored and re-entered
    /// around the stop.
    #[cfg(unix)]
    Suspend,
    Ignore,
}

/// Resolve a key press through the configured keymap, keeping the hardcoded
/// loop's precedence: quit, diff, scroll, Home/End, newline, send, backspace,
/// then character input. `Home`/`End`, backspace, and suspend are not
/// configurable.
fn resolve_key(
    keymap: &phoenix_tui::transcript::Keymap,
    key: crossterm::event::KeyEvent,
) -> KeyCommand {
    let pressed = (key.code, key.modifiers);
    if pressed == keymap.binding(KeyAction::Quit) {
        return KeyCommand::CancelOrQuit;
    }
    if pressed == keymap.binding(KeyAction::ToggleDiff) {
        return KeyCommand::ToggleDiff;
    }
    if pressed == keymap.binding(KeyAction::PageUp) {
        return KeyCommand::PageUp;
    }
    if pressed == keymap.binding(KeyAction::PageDown) {
        return KeyCommand::PageDown;
    }
    match key.code {
        KeyCode::Home => return KeyCommand::Home,
        KeyCode::End => return KeyCommand::End,
        _ => {}
    }
    if pressed == keymap.binding(KeyAction::Newline) {
        return KeyCommand::Newline;
    }
    if key.code == KeyCode::Enter {
        return KeyCommand::Send;
    }
    if key.code == KeyCode::Backspace {
        return KeyCommand::Backspace;
    }
    #[cfg(unix)]
    if key.code == KeyCode::Char('z') && key.modifiers.contains(KeyModifiers::CONTROL) {
        return KeyCommand::Suspend;
    }
    if let KeyCode::Char(ch) = key.code {
        return KeyCommand::Insert(ch);
    }
    KeyCommand::Ignore
}

/// Suspend the interface on Unix: restore the terminal, stop the process, and
/// re-enter the interface when the operator resumes it. The turn keeps its
/// state across the stop because the whole process is stopped and continued.
#[cfg(unix)]
fn suspend_and_resume(terminal: &mut DefaultTerminal) {
    // Leave the interface exactly as a normal exit would.
    ratatui::restore();
    // SIGTSTP stops the whole process (the turn task included); SIGCONT
    // resumes execution on the next line.
    unsafe {
        libc::raise(libc::SIGTSTP);
    }
    // Re-enter the interface: the setup `ratatui::init` performed, plus a
    // clear so the first draw repaints the alternate screen.
    let _ = crossterm::terminal::enable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::EnterAlternateScreen);
    let _ = terminal.clear();
}

/// Run the interactive loop until the operator quits.
#[allow(clippy::too_many_lines)]
async fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    session: &mut dyn TuiSession,
) -> Result<()> {
    // One fresh session per launch; the thread is created here and every turn
    // of this run lands on it.
    let thread_id = ThreadId::new();
    // The active turn's event stream, when one is running.
    let mut events: Option<TuiEventStream> = None;
    let mut running = false;

    loop {
        terminal.draw(|frame| phoenix_tui::transcript::draw(frame, app))?;
        if event::poll(std::time::Duration::from_millis(50))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    // A pending approval is answered with y/n before anything else. A
                    // failed decision leaves the prompt up: the next poll reflects the
                    // persisted state.
                    if let Some(approval) = app.pending_approval.clone() {
                        match key.code {
                            KeyCode::Char('y') | KeyCode::Char('Y') => {
                                match session.decide_approval(&approval.id, true, "tui").await {
                                    Ok(_) => {
                                        app.pending_approval = None;
                                        app.rows.push(Row::Notice(format!(
                                            "approved `{}`",
                                            approval.tool
                                        )));
                                    }
                                    Err(error) => {
                                        app.rows.push(Row::Error(format!(
                                            "approval: {}",
                                            error.message
                                        )));
                                    }
                                }
                            }
                            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => match session
                                .decide_approval(&approval.id, false, "tui")
                                .await
                            {
                                Ok(_) => {
                                    app.pending_approval = None;
                                    app.rows
                                        .push(Row::Notice(format!("denied `{}`", approval.tool)));
                                }
                                Err(error) => {
                                    app.rows
                                        .push(Row::Error(format!("approval: {}", error.message)));
                                }
                            },
                            _ => {}
                        }
                        continue;
                    }
                    match resolve_key(&app.keymap, key) {
                        KeyCommand::CancelOrQuit => {
                            if running {
                                session.cancel();
                                app.status = "interrupting…".into();
                            } else {
                                app.should_quit = true;
                            }
                        }
                        KeyCommand::ToggleDiff => {
                            app.show_diff = !app.show_diff;
                        }
                        KeyCommand::PageUp => {
                            app.scroll = app.scroll.saturating_add(10);
                        }
                        KeyCommand::PageDown => {
                            app.scroll = app.scroll.saturating_sub(10);
                        }
                        KeyCommand::Home => {
                            app.scroll = usize::MAX / 2;
                        }
                        KeyCommand::End => {
                            app.scroll = 0;
                        }
                        KeyCommand::Newline => {
                            // A line break inside the composer; the turn is sent with the
                            // configured send key.
                            app.composer.push('\n');
                        }
                        KeyCommand::Send if !running => {
                            if let Some(stream) = dispatch_send(app, session, thread_id).await {
                                events = Some(stream);
                                running = true;
                                app.status = "running…".into();
                            }
                        }
                        KeyCommand::Send => {}
                        KeyCommand::Backspace => {
                            app.composer.pop();
                        }
                        #[cfg(unix)]
                        KeyCommand::Suspend => suspend_and_resume(terminal),
                        KeyCommand::Insert(ch) => app.composer.push(ch),
                        KeyCommand::Ignore => {}
                    }
                }
            }
        }
        // Drain the turn's events into the transcript.
        drain_turn_events(app, events.as_mut());
        if !running {
            if let Some(text) = app.streaming.take() {
                if !text.is_empty() {
                    app.rows.push(Row::Assistant(text));
                }
            }
        }
        // Detect the end of a turn by watching the persisted run state, and keep
        // the approval prompt in step with the store.
        sync_turn_state(app, session, thread_id, &mut running).await;
        if app.should_quit {
            break;
        }
    }
    Ok(())
}

/// Submit the composer: run the slash command it may hold, apply a requested
/// model, and start the turn. Returns the turn's event stream when a prompt
/// was submitted.
async fn dispatch_send(
    app: &mut App,
    session: &mut dyn TuiSession,
    thread_id: ThreadId,
) -> Option<TuiEventStream> {
    let line = app.composer.clone();
    app.composer.clear();
    let prompt = app.submit(&line);
    // `/insights` is rendered by the session; a report never reaches the model.
    if let Some(run) = app.take_insights_request() {
        match session.usage_report(run.as_deref(), 200).await {
            Ok(lines) => {
                for line in lines {
                    app.rows.push(Row::Notice(line));
                }
            }
            Err(error) => app.rows.push(Row::Error(format!("insights: {error}"))),
        }
    }
    // `/model <name>` applies to the runtime before the next turn.
    if let Some(model) = app.take_requested_model() {
        match session.set_model(&model) {
            Ok(()) => app.status = format!("model: {model}"),
            Err(error) => app.rows.push(Row::Error(error.message)),
        }
    }
    let prompt = prompt?;
    match session.submit(thread_id, prompt) {
        Ok(stream) => Some(stream),
        Err(error) => {
            app.rows.push(Row::Error(error.message));
            None
        }
    }
}

/// Fold one turn's stream events into the transcript.
fn drain_turn_events(app: &mut App, events: Option<&mut TuiEventStream>) {
    let Some(stream) = events else {
        return;
    };
    while let Ok(event) = stream.try_recv() {
        match event {
            TuiStreamEvent::TextDelta { text, .. } => {
                let entry = app.streaming.get_or_insert_with(String::new);
                entry.push_str(&text);
            }
            TuiStreamEvent::ToolCallStarted { tool, .. } => {
                if let Some(text) = app.streaming.take() {
                    app.rows.push(Row::Assistant(text));
                }
                app.rows.push(Row::Tool {
                    name: tool,
                    detail: "running…".into(),
                });
            }
            TuiStreamEvent::ToolCallCompleted { tool, output, .. } => {
                let detail = output.lines().next().unwrap_or("").to_string();
                if let Some(row) = app
                    .rows
                    .iter_mut()
                    .rev()
                    .find(|row| matches!(row, Row::Tool { name, .. } if *name == tool))
                {
                    if let Row::Tool { detail: d, .. } = row {
                        *d = detail;
                    }
                }
                // The plan is shown in full: it is the one tool whose whole output
                // matters to the operator.
                if tool == "update_plan" && !output.is_empty() {
                    app.rows.push(Row::Plan(output));
                }
            }
            TuiStreamEvent::Error { message, .. } => {
                if let Some(text) = app.streaming.take() {
                    app.rows.push(Row::Assistant(text));
                }
                app.rows.push(Row::Error(message));
            }
            TuiStreamEvent::TurnDiff { unified_diff, .. } => {
                app.record_diff(unified_diff);
                app.rows.push(Row::Notice("workspace diff recorded".into()));
            }
            TuiStreamEvent::Started { .. } | TuiStreamEvent::Completed { .. } => {}
        }
    }
}

/// Watch the persisted run state for the turn's end, and keep the approval
/// prompt in step with the store.
///
/// While a turn runs, the first pending approval of any thread is offered (the
/// run parks on it). When idle, only this thread's approvals surface. A prompt
/// whose approval disappears — decided through another surface — clears; a
/// failed store read leaves the prompt untouched rather than flickering it
/// away.
async fn sync_turn_state(
    app: &mut App,
    session: &dyn TuiSession,
    thread_id: ThreadId,
    running: &mut bool,
) {
    if *running {
        if let Ok(Some(snapshot)) = session.run_snapshot(thread_id).await {
            if snapshot.state.is_terminal() {
                *running = false;
                app.status = match &snapshot.state {
                    TuiRunState::Completed => "ready".into(),
                    other => format!("turn {}", other.as_str()),
                };
            }
        }
    }
    let pending = session.pending_approvals(10).await.ok();
    let thread = thread_id.to_string();
    if *running && app.pending_approval.is_none() {
        if let Some(request) = pending.as_ref().and_then(|requests| requests.first()) {
            show_pending_approval(app, request);
        }
    }
    if app.pending_approval.is_none() {
        if let Some(request) = pending.as_ref().and_then(|requests| {
            requests
                .iter()
                .find(|request| request.thread_id.as_deref() == Some(thread.as_str()))
        }) {
            show_pending_approval(app, request);
        }
    }
    if let Some(current) = &app.pending_approval {
        if let Some(requests) = &pending {
            if !requests.iter().any(|request| request.id == current.id) {
                app.pending_approval = None;
            }
        }
    }
}

/// Surface one approval request in the transcript and status bar.
fn show_pending_approval(app: &mut App, request: &phoenix_tui_session::TuiApprovalRequest) {
    let detail = request
        .args_json
        .as_deref()
        .unwrap_or("")
        .chars()
        .take(120)
        .collect::<String>();
    app.pending_approval = Some(PendingApproval {
        id: request.id.clone(),
        tool: request.tool.clone(),
        detail,
    });
    app.status = format!("approval required: {} (y/n)", request.tool);
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use crossterm::event::KeyModifiers;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// A scripted session: the driver's tests drive the contract, not the
    /// runtime, so the loop behavior is verified deterministically.
    #[derive(Default)]
    struct FakeSession {
        stream_events: Mutex<VecDeque<TuiStreamEvent>>,
        run_state: Mutex<Option<TuiRunState>>,
        run_fails: AtomicUsize,
        pending: Mutex<Vec<phoenix_tui_session::TuiApprovalRequest>>,
        pending_fails: AtomicUsize,
        decisions: Mutex<Vec<(String, bool, String)>>,
        submitted: Mutex<Vec<String>>,
        models: Mutex<Vec<String>>,
        report: Mutex<Vec<String>>,
        report_fails: AtomicUsize,
        cancelled: AtomicUsize,
    }

    impl FakeSession {
        fn with_events(events: Vec<TuiStreamEvent>) -> Self {
            Self {
                stream_events: Mutex::new(events.into()),
                ..Self::default()
            }
        }

        fn set_run_state(&self, state: TuiRunState) {
            *self.run_state.lock().unwrap() = Some(state);
        }

        fn fail_next_run_snapshot(&self) {
            self.run_fails.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl TuiSession for FakeSession {
        fn known_models(&self) -> Vec<String> {
            self.models.lock().unwrap().clone()
        }

        fn default_model(&self) -> Option<String> {
            None
        }

        fn set_model(&mut self, model: &str) -> Result<(), phoenix_tui_session::TuiSessionError> {
            self.models.lock().unwrap().push(model.to_string());
            Ok(())
        }

        fn submit(
            &mut self,
            _thread_id: ThreadId,
            prompt: String,
        ) -> Result<TuiEventStream, phoenix_tui_session::TuiSessionError> {
            self.submitted.lock().unwrap().push(prompt);
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let events: Vec<_> = self.stream_events.lock().unwrap().drain(..).collect();
            for event in events {
                let _ = tx.send(event);
            }
            Ok(rx)
        }

        fn cancel(&self) {
            self.cancelled.fetch_add(1, Ordering::SeqCst);
        }

        async fn pending_approvals(
            &self,
            _limit: usize,
        ) -> Result<
            Vec<phoenix_tui_session::TuiApprovalRequest>,
            phoenix_tui_session::TuiSessionError,
        > {
            if self.pending_fails.swap(0, Ordering::SeqCst) > 0 {
                return Err(phoenix_tui_session::TuiSessionError::runtime("store down"));
            }
            Ok(self.pending.lock().unwrap().clone())
        }

        async fn decide_approval(
            &self,
            id: &str,
            allow: bool,
            actor: &str,
        ) -> Result<phoenix_tui_session::TuiApprovalDecision, phoenix_tui_session::TuiSessionError>
        {
            self.decisions
                .lock()
                .unwrap()
                .push((id.to_string(), allow, actor.to_string()));
            Ok(phoenix_tui_session::TuiApprovalDecision {
                id: id.to_string(),
                state: if allow {
                    "approved".into()
                } else {
                    "denied".into()
                },
            })
        }

        async fn run_snapshot(
            &self,
            _thread_id: ThreadId,
        ) -> Result<Option<phoenix_tui_session::TuiRunSnapshot>, phoenix_tui_session::TuiSessionError>
        {
            if self.run_fails.swap(0, Ordering::SeqCst) > 0 {
                return Err(phoenix_tui_session::TuiSessionError::runtime("store down"));
            }
            Ok(self.run_state.lock().unwrap().clone().map(|state| {
                phoenix_tui_session::TuiRunSnapshot {
                    run_id: "run_1".into(),
                    state,
                }
            }))
        }

        async fn usage_report(
            &self,
            _run: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<String>, phoenix_tui_session::TuiSessionError> {
            if self.report_fails.swap(0, Ordering::SeqCst) > 0 {
                return Err(phoenix_tui_session::TuiSessionError::runtime("store down"));
            }
            Ok(self.report.lock().unwrap().clone())
        }
    }

    fn approval(tool: &str, thread: &str) -> phoenix_tui_session::TuiApprovalRequest {
        phoenix_tui_session::TuiApprovalRequest {
            id: format!("apr_{tool}"),
            tool: tool.to_string(),
            args_json: Some("{\"command\":\"ls\"}".into()),
            thread_id: Some(thread.to_string()),
        }
    }

    #[tokio::test]
    async fn the_send_flow_dispatches_commands_and_submits_the_prompt() {
        let mut app = App::new("m".into());
        let mut session = FakeSession::default();
        // A prompt is submitted and the composer cleared.
        app.composer = "hello".into();
        assert!(dispatch_send(&mut app, &mut session, ThreadId::new())
            .await
            .is_some());
        assert_eq!(session.submitted.lock().unwrap().as_slice(), ["hello"]);
        assert!(app.composer.is_empty());
        // A slash command is never submitted: the first prompt stays the only one.
        app.composer = "/clear".into();
        assert!(dispatch_send(&mut app, &mut session, ThreadId::new())
            .await
            .is_none());
        assert_eq!(session.submitted.lock().unwrap().as_slice(), ["hello"]);
    }

    #[tokio::test]
    async fn the_insights_command_renders_the_session_report() {
        let mut app = App::new("m".into());
        let mut session = FakeSession::default();
        *session.report.lock().unwrap() = vec!["requests 3".into(), "failures 0".into()];
        app.composer = "/insights".into();
        assert!(dispatch_send(&mut app, &mut session, ThreadId::new())
            .await
            .is_none());
        let rows: Vec<String> = app
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Notice(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(rows.iter().any(|text| text == "requests 3"));
        assert!(rows.iter().any(|text| text == "failures 0"));
        // A failing report surfaces the operator-safe message.
        app.composer = "/insights".into();
        session.report_fails.store(1, Ordering::SeqCst);
        dispatch_send(&mut app, &mut session, ThreadId::new()).await;
        assert!(app
            .rows
            .iter()
            .any(|row| matches!(row, Row::Error(text) if text == "insights: store down")));
    }

    #[tokio::test]
    async fn the_model_command_applies_to_the_session() {
        let mut app = App::new("m".into());
        let mut session = FakeSession::default();
        app.set_known_models(vec!["m".into(), "other".into()]);
        app.composer = "/model other".into();
        dispatch_send(&mut app, &mut session, ThreadId::new()).await;
        assert_eq!(session.models.lock().unwrap().as_slice(), ["other"]);
        assert_eq!(app.status, "model: other");
    }

    #[tokio::test]
    async fn a_terminal_run_state_ends_the_turn_and_sets_the_status() {
        let mut app = App::new("m".into());
        let session = FakeSession::default();
        let mut running = true;
        // A running state keeps the turn alive.
        session.set_run_state(TuiRunState::Other("running".into()));
        sync_turn_state(&mut app, &session, ThreadId::new(), &mut running).await;
        assert!(running);
        // Completed returns to ready.
        session.set_run_state(TuiRunState::Completed);
        sync_turn_state(&mut app, &session, ThreadId::new(), &mut running).await;
        assert!(!running);
        assert_eq!(app.status, "ready");
        // Failed and cancelled name the state.
        let mut running = true;
        session.set_run_state(TuiRunState::Failed);
        sync_turn_state(&mut app, &session, ThreadId::new(), &mut running).await;
        assert!(!running);
        assert_eq!(app.status, "turn failed");
        // A failing snapshot read leaves the turn running.
        let mut running = true;
        session.fail_next_run_snapshot();
        sync_turn_state(&mut app, &session, ThreadId::new(), &mut running).await;
        assert!(running);
    }

    #[tokio::test]
    async fn the_approval_prompt_follows_the_store() {
        let mut app = App::new("m".into());
        let session = FakeSession::default();
        let thread = ThreadId::new();
        let mut running = true;
        // A running turn surfaces any pending approval.
        *session.pending.lock().unwrap() = vec![approval("shell_exec", "other-thread")];
        sync_turn_state(&mut app, &session, thread, &mut running).await;
        let shown = app.pending_approval.clone().expect("the prompt shows");
        assert_eq!(shown.tool, "shell_exec");
        assert_eq!(shown.detail, "{\"command\":\"ls\"}");
        assert_eq!(app.status, "approval required: shell_exec (y/n)");
        // A decision through another surface clears the prompt.
        *session.pending.lock().unwrap() = Vec::new();
        sync_turn_state(&mut app, &session, thread, &mut running).await;
        assert!(app.pending_approval.is_none());
        // When idle, only this thread's approval surfaces.
        *session.pending.lock().unwrap() = vec![approval("shell_exec", "other-thread")];
        let mut running = false;
        sync_turn_state(&mut app, &session, thread, &mut running).await;
        assert!(app.pending_approval.is_none());
        *session.pending.lock().unwrap() = vec![approval("fs_write", &thread.to_string())];
        sync_turn_state(&mut app, &session, thread, &mut running).await;
        assert_eq!(
            app.pending_approval.expect("this thread's approval").tool,
            "fs_write"
        );
    }

    #[tokio::test]
    async fn a_failed_approval_listing_keeps_the_prompt_up() {
        let mut app = App::new("m".into());
        let session = FakeSession::default();
        app.pending_approval = Some(PendingApproval {
            id: "apr_x".into(),
            tool: "shell_exec".into(),
            detail: "{}".into(),
        });
        session.pending_fails.store(1, Ordering::SeqCst);
        sync_turn_state(&mut app, &session, ThreadId::new(), &mut false).await;
        assert!(
            app.pending_approval.is_some(),
            "a failed read must not clear the prompt"
        );
    }

    #[test]
    fn streamed_events_become_transcript_rows() {
        let mut app = App::new("m".into());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tx.send(TuiStreamEvent::TextDelta {
            run_id: "run_1".into(),
            text: "he".into(),
        })
        .unwrap();
        tx.send(TuiStreamEvent::TextDelta {
            run_id: "run_1".into(),
            text: "llo".into(),
        })
        .unwrap();
        tx.send(TuiStreamEvent::ToolCallStarted {
            run_id: "run_1".into(),
            call_id: "c1".into(),
            tool: "shell_exec".into(),
        })
        .unwrap();
        tx.send(TuiStreamEvent::ToolCallCompleted {
            run_id: "run_1".into(),
            call_id: "c1".into(),
            tool: "shell_exec".into(),
            is_error: false,
            output: "total 0".into(),
        })
        .unwrap();
        tx.send(TuiStreamEvent::ToolCallCompleted {
            run_id: "run_1".into(),
            call_id: "c2".into(),
            tool: "update_plan".into(),
            is_error: false,
            output: "1. first step".into(),
        })
        .unwrap();
        tx.send(TuiStreamEvent::Error {
            message: "boom".into(),
            cancelled: false,
        })
        .unwrap();
        tx.send(TuiStreamEvent::TurnDiff {
            run_id: "run_1".into(),
            unified_diff: "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-old\n+new\n".into(),
        })
        .unwrap();
        drop(tx);
        let mut stream = rx;
        drain_turn_events(&mut app, Some(&mut stream));
        // The streaming text flushed when the tool started.
        assert_eq!(app.rows[1], Row::Assistant("hello".into()));
        assert_eq!(
            app.rows[2],
            Row::Tool {
                name: "shell_exec".into(),
                detail: "total 0".into()
            }
        );
        assert_eq!(app.rows[3], Row::Plan("1. first step".into()));
        assert_eq!(app.rows[4], Row::Error("boom".into()));
        assert!(app
            .rows
            .iter()
            .any(|row| matches!(row, Row::Notice(text) if text == "workspace diff recorded")));
        assert_eq!(app.diff_history.len(), 1);
        // An empty stream leaves nothing behind.
        drain_turn_events(&mut app, Some(&mut stream));
        assert_eq!(app.rows.len(), 6);
    }

    #[test]
    fn keys_resolve_through_the_keymap_with_the_documented_precedence() {
        let keymap = phoenix_tui::transcript::Keymap::default();
        let key = |code: KeyCode, modifiers: KeyModifiers| {
            crossterm::event::KeyEvent::new(code, modifiers)
        };
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            KeyCommand::CancelOrQuit
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            KeyCommand::ToggleDiff
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::PageUp, KeyModifiers::empty())),
            KeyCommand::PageUp
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::PageDown, KeyModifiers::empty())),
            KeyCommand::PageDown
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Home, KeyModifiers::empty())),
            KeyCommand::Home
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::End, KeyModifiers::empty())),
            KeyCommand::End
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Enter, KeyModifiers::ALT)),
            KeyCommand::Newline
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Enter, KeyModifiers::empty())),
            KeyCommand::Send
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Backspace, KeyModifiers::empty())),
            KeyCommand::Backspace
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Char('a'), KeyModifiers::empty())),
            KeyCommand::Insert('a')
        );
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            KeyCommand::Insert('x')
        );
        #[cfg(unix)]
        assert_eq!(
            resolve_key(&keymap, key(KeyCode::Char('z'), KeyModifiers::CONTROL)),
            KeyCommand::Suspend
        );
        // A rebound quit moves the action with it: ctrl+c becomes plain text.
        let mut rebound = phoenix_tui::transcript::Keymap::default();
        rebound.apply(&[("quit".to_string(), "ctrl+q".to_string())]);
        assert_eq!(
            resolve_key(&rebound, key(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            KeyCommand::CancelOrQuit
        );
        assert_eq!(
            resolve_key(&rebound, key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            KeyCommand::Insert('c')
        );
    }
}
