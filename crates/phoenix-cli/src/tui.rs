//! `phoenix tui` — the terminal interface over the Phoenix agent runtime.
//!
//! A ratatui front-end with a scrollable transcript, a streaming assistant pane, a
//! composer, slash commands, an approval prompt and a status bar. A turn runs
//! through the same `AgentRunner` the exec pipeline uses, so the tool policy,
//! approvals and interruption behave identically.

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::ThreadId;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::DefaultTerminal;
use std::sync::Arc;

/// A row in the transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// A system notice.
    Notice(String),
    /// A user message.
    User(String),
    /// An assistant message (possibly still streaming).
    Assistant(String),
    /// A tool call and its outcome.
    Tool { name: String, detail: String },
    /// An error line.
    Error(String),
}

impl Row {
    fn render(&self) -> Line<'static> {
        match self {
            Row::Notice(text) => Line::from(Span::styled(
                text.clone(),
                Style::default().fg(Color::DarkGray),
            )),
            Row::User(text) => Line::from(vec![
                Span::styled("› ", Style::default().fg(Color::Cyan)),
                Span::raw(text.clone()),
            ]),
            Row::Assistant(text) => Line::from(vec![
                Span::styled(" ", Style::default()),
                Span::raw(text.clone()),
            ]),
            Row::Tool { name, detail } => Line::from(vec![
                Span::styled("⚙ ", Style::default().fg(Color::Yellow)),
                Span::styled(name.clone(), Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(format!(" {detail}"), Style::default().fg(Color::DarkGray)),
            ]),
            Row::Error(text) => Line::from(vec![
                Span::styled("✗ ", Style::default().fg(Color::Red)),
                Span::styled(text.clone(), Style::default().fg(Color::Red)),
            ]),
        }
    }
}

/// A pending approval awaiting a keyboard answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    pub id: String,
    pub tool: String,
    pub detail: String,
}

/// The TUI state.
pub struct App {
    rows: Vec<Row>,
    composer: String,
    status: String,
    model: String,
    thread_id: ThreadId,
    pending_approval: Option<PendingApproval>,
    should_quit: bool,
    /// The text of the assistant row that is currently streaming.
    streaming: Option<String>,
}

impl App {
    fn new(model: String) -> Self {
        Self {
            rows: vec![Row::Notice(
                "Phoenix TUI. Enter sends a turn; /help lists commands.".into(),
            )],
            composer: String::new(),
            status: "ready".into(),
            model,
            thread_id: ThreadId::new(),
            pending_approval: None,
            should_quit: false,
            streaming: None,
        }
    }

    /// Handle a submitted composer line. Slash commands never reach the model.
    pub fn submit(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        match line {
            "/quit" | "/exit" => {
                self.should_quit = true;
                return None;
            }
            "/clear" => {
                self.rows.clear();
                self.rows.push(Row::Notice("Transcript cleared.".into()));
                return None;
            }
            "/help" => {
                self.rows.push(Row::Notice(
                    "commands: /help, /clear, /model, /approvals, /diff, /quit. \
                     Ctrl-C interrupts the active turn; y/n answers a pending approval."
                        .into(),
                ));
                return None;
            }
            "/model" => {
                self.rows
                    .push(Row::Notice(format!("model: {}", self.model)));
                return None;
            }
            "/diff" => {
                self.rows.push(Row::Notice(
                    "the last turn's diff is recorded as a `turn.diff` event; \
                     `phoenix trace THREAD_ID` prints the rollout."
                        .into(),
                ));
                return None;
            }
            "/approvals" => {
                self.rows.push(Row::Notice(match &self.pending_approval {
                    Some(approval) => format!("pending: {} {}", approval.tool, approval.detail),
                    None => "no pending approval".into(),
                }));
                return None;
            }
            other if other.starts_with('/') => {
                self.rows
                    .push(Row::Error(format!("unknown command `{other}`; try /help")));
                return None;
            }
            other => {
                self.rows.push(Row::User(other.to_string()));
                return Some(other.to_string());
            }
        }
    }
}

/// Run the terminal interface.
pub fn run() -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run_async(config))
}

async fn run_async(config: Config) -> Result<()> {
    let (store, _ephemeral) = crate::exec::open_store(&config, false)?;
    let usage_sink = Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(&config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let (tools, _plugin_host, _statuses) =
        crate::setup::build_tooling(&config, store.clone(), false)
            .await
            .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    let agent = AgentRunner::new(store.clone(), config.clone(), models, tools);
    let model = config
        .default_model
        .clone()
        .unwrap_or_else(|| "<none>".into());
    let mut app = App::new(model);
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, &mut app, &agent, &store).await;
    ratatui::restore();
    result
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    agent: &AgentRunner,
    store: &phoenix_storage::Store,
) -> Result<()> {
    // The agent turn runs in the background; the UI polls its events.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<phoenix_agent::AgentStreamEvent>();
    let mut running = false;
    let mut cancel: Option<tokio_util::sync::CancellationToken> = None;

    loop {
        terminal.draw(|frame| draw(frame, app))?;
        if event::poll(std::time::Duration::from_millis(50))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    // A pending approval is answered with y/n before anything else.
                    if let Some(approval) = app.pending_approval.clone() {
                        match key.code {
                            KeyCode::Char('y') | KeyCode::Char('Y') => {
                                decide_approval(store, &approval, true).await;
                                app.pending_approval = None;
                                app.rows
                                    .push(Row::Notice(format!("approved `{}`", approval.tool)));
                            }
                            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                                decide_approval(store, &approval, false).await;
                                app.pending_approval = None;
                                app.rows
                                    .push(Row::Notice(format!("denied `{}`", approval.tool)));
                            }
                            _ => {}
                        }
                        continue;
                    }
                    match (key.code, key.modifiers) {
                        (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                            if let Some(token) = &cancel {
                                token.cancel();
                                app.status = "interrupting…".into();
                            } else {
                                app.should_quit = true;
                            }
                        }
                        (KeyCode::Enter, _) if !running => {
                            let line = app.composer.clone();
                            app.composer.clear();
                            if let Some(prompt) = app.submit(&line) {
                                let thread_id = app.thread_id;
                                let agent = agent.clone();
                                let tx = tx.clone();
                                let token = tokio_util::sync::CancellationToken::new();
                                cancel = Some(token.clone());
                                running = true;
                                app.status = "running…".into();
                                tokio::spawn(async move {
                                    let mut stream = agent
                                        .execute_turn_stream_cancellable(thread_id, prompt, token);
                                    while let Some(event) = stream.recv().await {
                                        if tx.send(event).is_err() {
                                            break;
                                        }
                                    }
                                });
                            }
                        }
                        (KeyCode::Enter, _) => {}
                        (KeyCode::Backspace, _) => {
                            app.composer.pop();
                        }
                        (KeyCode::Char(ch), _) => app.composer.push(ch),
                        _ => {}
                    }
                }
            }
        }
        // Drain the agent events.
        while let Ok(event) = rx.try_recv() {
            match event {
                phoenix_agent::AgentStreamEvent::TextDelta { text, .. } => {
                    let entry = app.streaming.get_or_insert_with(String::new);
                    entry.push_str(&text);
                }
                phoenix_agent::AgentStreamEvent::ToolCallStarted { tool, .. } => {
                    if let Some(text) = app.streaming.take() {
                        app.rows.push(Row::Assistant(text));
                    }
                    app.rows.push(Row::Tool {
                        name: tool,
                        detail: "running…".into(),
                    });
                }
                phoenix_agent::AgentStreamEvent::ToolCallCompleted { tool, output, .. } => {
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
                }
                phoenix_agent::AgentStreamEvent::Error { message, .. } => {
                    if let Some(text) = app.streaming.take() {
                        app.rows.push(Row::Assistant(text));
                    }
                    app.rows.push(Row::Error(message));
                }
                phoenix_agent::AgentStreamEvent::TurnDiff { .. } => {
                    app.rows.push(Row::Notice("workspace diff recorded".into()));
                }
                _ => {}
            }
        }
        if !running {
            if let Some(text) = app.streaming.take() {
                if !text.is_empty() {
                    app.rows.push(Row::Assistant(text));
                }
            }
        }
        // Detect the end of a turn by watching the persisted run state.
        if running {
            let runs = store
                .list_runs_for_thread(app.thread_id, 1)
                .await
                .unwrap_or_default();
            if let Some(run) = runs.first() {
                if matches!(run.state.as_str(), "completed" | "failed" | "cancelled") {
                    running = false;
                    cancel = None;
                    app.status = if run.state == "completed" {
                        "ready".into()
                    } else {
                        format!("turn {}", run.state)
                    };
                }
            }
            // A parked approval is answered from the keyboard.
            if app.pending_approval.is_none() {
                let pending = store.list_pending_approvals(10).await.unwrap_or_default();
                if let Some(row) = pending.first() {
                    let id = row.id.clone();
                    let tool = row.tool.clone();
                    let detail = row
                        .args_json
                        .as_deref()
                        .unwrap_or("")
                        .chars()
                        .take(120)
                        .collect::<String>();
                    app.pending_approval = Some(PendingApproval {
                        id,
                        tool: tool.clone(),
                        detail,
                    });
                    app.status = format!("approval required: {tool} (y/n)");
                }
            }
        }
        if app.should_quit {
            break;
        }
    }
    Ok(())
}

/// Record an operator decision for a pending approval.
async fn decide_approval(store: &phoenix_storage::Store, approval: &PendingApproval, allow: bool) {
    let id: phoenix_core::ApprovalId = match approval.id.parse() {
        Ok(id) => id,
        Err(_) => return,
    };
    let _ = store
        .decide_tool_approval(id, allow, "tui", None, None)
        .await;
}

/// Render the terminal interface.
fn draw(frame: &mut ratatui::Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(frame.area());
    let lines: Vec<Line> = app.rows.iter().map(|row| row.render()).collect();
    let transcript = Paragraph::new(Text::from(lines))
        .block(Block::default().borders(Borders::ALL).title("Phoenix"))
        .wrap(Wrap { trim: false })
        .scroll((
            app.rows
                .len()
                .saturating_sub(chunks[0].height.saturating_sub(2) as usize) as u16,
            0,
        ));
    frame.render_widget(transcript, chunks[0]);
    let composer = Paragraph::new(app.composer.as_str())
        .block(Block::default().borders(Borders::ALL).title("Composer"));
    frame.render_widget(composer, chunks[1]);
    let status_text = match &app.pending_approval {
        Some(approval) => format!("approval required: {} (y/n)", approval.tool),
        None => app.status.clone(),
    };
    let status = Paragraph::new(Line::from(vec![
        Span::styled("model ", Style::default().fg(Color::DarkGray)),
        Span::raw(app.model.clone()),
        Span::styled("  •  ", Style::default().fg(Color::DarkGray)),
        Span::raw(status_text),
    ]));
    frame.render_widget(status, chunks[2]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    #[test]
    fn slash_commands_do_not_reach_the_model() {
        let mut app = App::new("m".into());
        assert!(app.submit("/help").is_none());
        assert!(app.submit("/quit").is_none());
        assert!(app.should_quit);
        assert_eq!(app.submit("/nope"), None);
        assert_eq!(app.submit("hello"), Some("hello".to_string()));
    }

    #[test]
    fn a_pending_approval_is_reported_in_the_status_line() {
        let mut app = App::new("m".into());
        assert!(app.pending_approval.is_none());
        app.pending_approval = Some(PendingApproval {
            id: "apr_1".into(),
            tool: "shell_exec".into(),
            detail: "{}".into(),
        });
        let backend = TestBackend::new(80, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let rendered: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(rendered.contains("shell_exec"));
    }

    #[test]
    fn renders_transcript_and_composer() {
        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new("m".into());
        app.composer = "hello".to_string();
        app.rows.push(Row::User("hi".into()));
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let rendered: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(rendered.contains("Phoenix"));
        assert!(rendered.contains("hello"));
        assert!(rendered.contains("hi"));
    }
}
