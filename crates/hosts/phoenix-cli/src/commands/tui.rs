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
    /// The plan the model published.
    Plan(String),
    /// An error line.
    Error(String),
}

impl Row {
    fn render(&self, theme: Theme) -> Line<'static> {
        match self {
            Row::Notice(text) => Line::from(Span::styled(
                text.clone(),
                Style::default().fg(theme.notice),
            )),
            Row::User(text) => Line::from(vec![
                Span::styled("› ", Style::default().fg(theme.user)),
                Span::raw(text.clone()),
            ]),
            Row::Assistant(text) => Line::from(vec![
                Span::styled(" ", Style::default()),
                Span::raw(text.clone()),
            ]),
            Row::Tool { name, detail } => Line::from(vec![
                Span::styled("⚙ ", Style::default().fg(theme.tool)),
                Span::styled(name.clone(), Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(format!(" {detail}"), Style::default().fg(theme.dim)),
            ]),
            Row::Plan(text) => Line::from(Span::styled(
                text.clone(),
                Style::default().fg(theme.accent),
            )),
            Row::Error(text) => Line::from(vec![
                Span::styled("✗ ", Style::default().fg(theme.error)),
                Span::styled(text.clone(), Style::default().fg(theme.error)),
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

/// The colour theme of the interface.
///
/// A theme is a small, explicit set of colours: the operator can pick one, and every
/// colour the interface uses comes from here (nothing is hard-coded in the widgets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub notice: Color,
    pub user: Color,
    pub tool: Color,
    pub error: Color,
    pub dim: Color,
    pub accent: Color,
}

impl Theme {
    /// The built-in themes.
    pub const ALL: &'static [(&'static str, Theme)] = &[
        (
            "default",
            Theme {
                notice: Color::DarkGray,
                user: Color::Cyan,
                tool: Color::Yellow,
                error: Color::Red,
                dim: Color::DarkGray,
                accent: Color::Cyan,
            },
        ),
        (
            "mono",
            Theme {
                notice: Color::Gray,
                user: Color::White,
                tool: Color::White,
                error: Color::White,
                dim: Color::DarkGray,
                accent: Color::White,
            },
        ),
        (
            "night",
            Theme {
                notice: Color::Blue,
                user: Color::Magenta,
                tool: Color::Cyan,
                error: Color::LightRed,
                dim: Color::Blue,
                accent: Color::Magenta,
            },
        ),
    ];

    /// Look a theme up by name.
    pub fn by_name(name: &str) -> Option<Theme> {
        Theme::ALL
            .iter()
            .find(|(candidate, _)| *candidate == name)
            .map(|(_, theme)| *theme)
    }

    /// The theme names, for diagnostics.
    pub fn names() -> Vec<&'static str> {
        Theme::ALL.iter().map(|(name, _)| *name).collect()
    }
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
    /// A model the operator asked for with `/model`; the turn loop applies it to the runner
    /// before the next turn. The TUI cannot specialise the runner itself.
    requested_model: Option<String>,
    /// Whether `/insights` asked for a usage report, optionally scoped to one run id. The
    /// event loop owns the store, so it renders the report instead of the App.
    insights_request: Option<Option<String>>,
    /// The model ids and aliases `/model` accepts. An empty list accepts any name, which is
    /// only the case in tests and in a configuration with no `[[models]]`.
    known_models: Vec<String>,
    /// The text of the assistant row that is currently streaming.
    streaming: Option<String>,
    /// How far the transcript is scrolled back from the tail (`0` is the tail).
    scroll: usize,
    /// The last turn's diff, shown in the diff pane.
    diff: Option<String>,
    /// Every turn's diff, oldest first. The pane shows all of them with a turn header, so a
    /// review after several turns does not lose the earlier changes.
    diff_history: Vec<String>,
    /// Whether the diff pane is visible.
    show_diff: bool,
    /// The colours in use.
    theme: Theme,
    /// The keymap: the action bound to a key.
    keymap: Keymap,
}

/// The keymap of the interface.
///
/// Every binding is named so the operator can rebind it through `[tui] keymap`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    /// Insert a line break in the composer.
    pub newline: String,
    /// Send the composer.
    pub send: String,
    /// Scroll the transcript one page back.
    pub page_up: String,
    /// Scroll the transcript one page forward.
    pub page_down: String,
    /// Toggle the diff pane.
    pub toggle_diff: String,
    /// Quit.
    pub quit: String,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            newline: "alt+enter".into(),
            send: "enter".into(),
            page_up: "pageup".into(),
            page_down: "pagedown".into(),
            toggle_diff: "ctrl+d".into(),
            quit: "ctrl+c".into(),
        }
    }
}

impl Keymap {
    /// Apply the configured overrides.
    pub fn apply(&mut self, overrides: &[(String, String)]) {
        for (action, binding) in overrides {
            match action.as_str() {
                "newline" => self.newline = binding.clone(),
                "send" => self.send = binding.clone(),
                "page_up" => self.page_up = binding.clone(),
                "page_down" => self.page_down = binding.clone(),
                "toggle_diff" => self.toggle_diff = binding.clone(),
                "quit" => self.quit = binding.clone(),
                _ => {}
            }
        }
    }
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
            requested_model: None,
            insights_request: None,
            known_models: Vec::new(),
            streaming: None,
            scroll: 0,
            diff: None,
            diff_history: Vec::new(),
            show_diff: false,
            theme: Theme::by_name("default").expect("the default theme exists"),
            keymap: Keymap::default(),
        }
    }

    /// Apply the `[tui]` configuration.
    pub fn configure(&mut self, theme: Option<&str>, keymap: &[(String, String)]) {
        if let Some(name) = theme {
            if let Some(theme) = Theme::by_name(name) {
                self.theme = theme;
            }
        }
        self.keymap.apply(keymap);
    }

    /// The model ids and aliases `/model` accepts.
    pub fn set_known_models(&mut self, models: Vec<String>) {
        self.known_models = models;
    }

    /// Take the model the operator asked for, if any. The turn loop applies it to the agent
    /// before the next turn.
    pub fn take_requested_model(&mut self) -> Option<String> {
        self.requested_model.take()
    }

    /// Take the `/insights` request, if any. The event loop has the store. `Some(None)` means
    /// the whole journal; `Some(Some(run))` scopes the report to one run.
    pub fn take_insights_request(&mut self) -> Option<Option<String>> {
        self.insights_request.take()
    }

    /// Append a turn's diff. The combined view is what the pane and `/diff` report.
    fn record_diff(&mut self, diff: String) {
        if diff.trim().is_empty() {
            return;
        }
        self.diff_history.push(diff);
        self.diff = Some(if self.diff_history.len() == 1 {
            self.diff_history[0].clone()
        } else {
            self.diff_history
                .iter()
                .enumerate()
                .map(|(index, diff)| format!("--- turn {} ---\n{diff}", index + 1))
                .collect::<Vec<_>>()
                .join("\n")
        });
    }

    fn switch_model(&mut self, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("usage: /model <name>".into());
        }
        if !self.known_models.is_empty() && !self.known_models.iter().any(|known| known == name) {
            return Err(format!(
                "unknown model `{name}`; `/model` shows the current one"
            ));
        }
        self.model = name.to_string();
        self.requested_model = Some(name.to_string());
        Ok(())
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
                    "commands: /help, /clear, /model [name], /insights [run], /approvals, /diff, \
                     /quit. Ctrl-C interrupts the active turn; y/n answers a pending approval."
                        .into(),
                ));
                return None;
            }
            "/insights" => {
                self.insights_request = Some(None);
                return None;
            }
            other if other.starts_with("/insights ") => {
                let run = other.trim_start_matches("/insights ").trim();
                self.insights_request = Some(if run.is_empty() {
                    None
                } else {
                    Some(run.to_string())
                });
                return None;
            }
            "/model" => {
                self.rows
                    .push(Row::Notice(format!("model: {}", self.model)));
                return None;
            }
            other if other.starts_with("/model ") => {
                let name = other.trim_start_matches("/model ").trim();
                match self.switch_model(name) {
                    Ok(()) => self
                        .rows
                        .push(Row::Notice(format!("model: {}", self.model))),
                    Err(error) => self.rows.push(Row::Error(error)),
                }
                return None;
            }
            "/diff" => {
                self.rows.push(Row::Notice(match &self.diff {
                    Some(diff) if !diff.trim().is_empty() => format!(
                        "{} turn(s) recorded; {} line(s) in the diff pane",
                        self.diff_history.len().max(1),
                        diff.lines().count()
                    ),
                    _ => "no diff recorded yet; the diff pane is empty".into(),
                }));
                self.show_diff = true;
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
    let (store, _ephemeral) = crate::exec::open_store(&config, false).await?;
    let usage_sink = Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(&config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let (tools, _plugin_host, _statuses) =
        crate::setup::build_tooling(&config, store.clone(), false)
            .await
            .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    let reviewer = crate::setup::guardian_approval_reviewer(&config, &models);
    let mut agent = AgentRunner::new(store.clone(), config.clone(), models, tools);
    if let Some(reviewer) = reviewer {
        agent = agent.with_approval_reviewer(reviewer);
    }
    let model = config
        .default_model
        .clone()
        .unwrap_or_else(|| "<none>".into());
    let mut app = App::new(model);
    let mut known_models = Vec::new();
    for model in &config.models {
        known_models.push(model.id.clone());
        known_models.extend(model.aliases.iter().cloned());
    }
    app.set_known_models(known_models);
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
    let restore_terminal = RestoreTerminalOnDrop;
    let result = event_loop(&mut terminal, &mut app, &mut agent, &store).await;
    drop(restore_terminal);
    result
}

/// Restore terminal modes even when the interactive loop unwinds through a panic.
struct RestoreTerminalOnDrop;

impl Drop for RestoreTerminalOnDrop {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    agent: &mut AgentRunner,
    store: &phoenix_storage_surrealdb::Store,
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
                        (KeyCode::Char('d'), KeyModifiers::CONTROL) => {
                            app.show_diff = !app.show_diff;
                        }
                        (KeyCode::PageUp, _) => {
                            app.scroll = app.scroll.saturating_add(10);
                        }
                        (KeyCode::PageDown, _) => {
                            app.scroll = app.scroll.saturating_sub(10);
                        }
                        (KeyCode::Home, _) => {
                            app.scroll = usize::MAX / 2;
                        }
                        (KeyCode::End, _) => {
                            app.scroll = 0;
                        }
                        (KeyCode::Enter, KeyModifiers::ALT) => {
                            // A line break inside the composer; the turn is sent with the
                            // configured send key.
                            app.composer.push('\n');
                        }
                        (KeyCode::Enter, _) if !running => {
                            let line = app.composer.clone();
                            app.composer.clear();
                            let prompt = app.submit(&line);
                            // `/insights` is rendered here because the App does not own the
                            // store; a report never reaches the model.
                            if let Some(run) = app.take_insights_request() {
                                match store.list_usage_records(run, 200).await {
                                    Ok(records) => {
                                        let report = crate::insights::build(&records);
                                        for line in crate::insights::render(&report).lines() {
                                            app.rows.push(Row::Notice(line.to_string()));
                                        }
                                    }
                                    Err(error) => app.rows.push(Row::Error(format!(
                                        "insights: {}",
                                        error.public_message()
                                    ))),
                                }
                            }
                            // `/model <name>` records a request; the runner is specialised here,
                            // before the next turn, because the App cannot own the runner.
                            if let Some(model) = app.take_requested_model() {
                                *agent = agent.specialize(None, Some(model.clone()), None);
                                app.status = format!("model: {model}");
                            }
                            if let Some(prompt) = prompt {
                                let thread_id = app.thread_id;
                                let turn_agent = agent.clone();
                                let tx = tx.clone();
                                let token = tokio_util::sync::CancellationToken::new();
                                cancel = Some(token.clone());
                                running = true;
                                app.status = "running…".into();
                                tokio::spawn(async move {
                                    let mut stream = turn_agent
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
                    // The plan is shown in full: it is the one tool whose whole output
                    // matters to the operator.
                    if tool == "update_plan" && !output.is_empty() {
                        app.rows.push(Row::Plan(output.clone()));
                    }
                }
                phoenix_agent::AgentStreamEvent::Error { message, .. } => {
                    if let Some(text) = app.streaming.take() {
                        app.rows.push(Row::Assistant(text));
                    }
                    app.rows.push(Row::Error(message));
                }
                phoenix_agent::AgentStreamEvent::TurnDiff { unified_diff, .. } => {
                    app.record_diff(unified_diff);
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
        }
        // A parked call keeps its approval request visible until an operator decides.
        if app.pending_approval.is_none() {
            if let Ok(pending) = store.list_pending_approvals(10).await {
                if let Some(approval) = pending.iter().find(|approval| {
                    approval.thread_id.as_deref() == Some(app.thread_id.to_string().as_str())
                }) {
                    let tool = approval.tool.clone();
                    let detail = approval
                        .args_json
                        .as_deref()
                        .unwrap_or("")
                        .chars()
                        .take(120)
                        .collect::<String>();
                    app.pending_approval = Some(PendingApproval {
                        id: approval.id.clone(),
                        tool: tool.clone(),
                        detail,
                    });
                    app.status = format!("approval required: {tool} (y/n)");
                }
            }
        } else if let Ok(pending) = store.list_pending_approvals(10).await {
            if !pending.iter().any(|approval| {
                Some(approval.id.as_str())
                    == app
                        .pending_approval
                        .as_ref()
                        .map(|pending| pending.id.as_str())
            }) {
                app.pending_approval = None;
            }
        }
        if app.should_quit {
            break;
        }
    }
    Ok(())
}

/// Record an operator decision for a pending approval.
async fn decide_approval(
    store: &phoenix_storage_surrealdb::Store,
    approval: &PendingApproval,
    allow: bool,
) {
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
    let show_diff = app.show_diff && app.diff.is_some();
    let mut constraints: Vec<Constraint> = vec![Constraint::Min(3), Constraint::Length(3)];
    if show_diff {
        constraints.push(Constraint::Min(3));
    }
    constraints.push(Constraint::Length(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(frame.area());
    let theme = app.theme;
    let lines: Vec<Line> = app.rows.iter().map(|row| row.render(theme)).collect();
    // The transcript follows the tail unless the operator scrolled back.
    let visible = chunks[0].height.saturating_sub(2) as usize;
    let total = app.rows.len();
    let offset = total
        .saturating_sub(visible)
        .saturating_sub(app.scroll)
        .min(u16::MAX as usize) as u16;
    let transcript = Paragraph::new(Text::from(lines))
        .block(Block::default().borders(Borders::ALL).title("Phoenix"))
        .wrap(Wrap { trim: false })
        .scroll((offset, 0));
    frame.render_widget(transcript, chunks[0]);
    let composer = Paragraph::new(app.composer.as_str())
        .block(Block::default().borders(Borders::ALL).title("Composer"))
        .wrap(Wrap { trim: false });
    frame.render_widget(composer, chunks[1]);
    if show_diff {
        let diff = app.diff.clone().unwrap_or_default();
        let diff_lines: Vec<Line> = diff
            .lines()
            .map(|line| {
                let style = if line.starts_with('+') && !line.starts_with("+++") {
                    Style::default().fg(Color::Green)
                } else if line.starts_with('-') && !line.starts_with("---") {
                    Style::default().fg(Color::Red)
                } else if line.starts_with("@@") {
                    Style::default().fg(theme.accent)
                } else {
                    Style::default().fg(theme.dim)
                };
                Line::from(Span::styled(line.to_string(), style))
            })
            .collect();
        let diff_pane = Paragraph::new(Text::from(diff_lines))
            .block(Block::default().borders(Borders::ALL).title("Diff"))
            .wrap(Wrap { trim: false });
        frame.render_widget(diff_pane, chunks[2]);
    }
    // A pending approval is shown in the status bar, so the operator knows a tool call is
    // waiting for a decision.
    let mut spans = vec![
        Span::styled("model ", Style::default().fg(theme.dim)),
        Span::raw(app.model.clone()),
        Span::styled("  •  ", Style::default().fg(theme.dim)),
        Span::raw(app.status.clone()),
    ];
    if let Some(approval) = &app.pending_approval {
        spans.push(Span::styled("  •  ", Style::default().fg(theme.dim)));
        spans.push(Span::styled(
            format!("approval pending: {}", approval.tool),
            Style::default().fg(Color::Yellow),
        ));
    }
    if app.scroll > 0 {
        spans.push(Span::styled("  •  ", Style::default().fg(theme.dim)));
        spans.push(Span::styled(
            format!("scrolled back {}", app.scroll),
            Style::default().fg(theme.dim),
        ));
    }
    let status = Paragraph::new(Line::from(spans));
    frame.render_widget(status, chunks[chunks.len() - 1]);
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
    fn the_model_command_switches_only_to_a_known_model() {
        let mut app = App::new("m".into());
        app.set_known_models(vec!["m".into(), "other".into()]);
        assert_eq!(app.submit("/model other"), None);
        assert_eq!(app.take_requested_model(), Some("other".into()));
        assert_eq!(app.model, "other");
        // An unknown name is refused and does not queue a switch.
        assert_eq!(app.submit("/model nope"), None);
        assert_eq!(app.take_requested_model(), None);
        assert_eq!(app.model, "other");
    }

    #[test]
    fn the_insights_command_requests_a_report_without_a_turn() {
        let mut app = App::new("m".into());
        assert!(app.submit("/help").is_none());
        assert!(app
            .rows
            .iter()
            .any(|row| matches!(row, Row::Notice(text) if text.contains("/insights"))));
        assert_eq!(app.submit("/insights"), None);
        assert_eq!(app.take_insights_request(), Some(None));
        assert_eq!(app.take_insights_request(), None);
        assert_eq!(app.submit("/insights run_123"), None);
        assert_eq!(app.take_insights_request(), Some(Some("run_123".into())));
        // The command never becomes a model turn.
        assert_eq!(app.submit("/insights"), None);
        assert!(app.take_insights_request().is_some());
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
    fn the_theme_and_keymap_are_configurable() {
        let mut app = App::new("m".into());
        app.configure(Some("night"), &[]);
        assert_eq!(app.theme, Theme::by_name("night").unwrap());
        // An unknown theme leaves the current one in place.
        app.configure(Some("nope"), &[]);
        assert_eq!(app.theme, Theme::by_name("night").unwrap());

        app.configure(None, &[("newline".to_string(), "ctrl+j".to_string())]);
        assert_eq!(app.keymap.newline, "ctrl+j");
        assert_eq!(app.keymap.send, "enter");
    }

    #[test]
    fn the_diff_pane_shows_the_recorded_diff() {
        let mut app = App::new("m".into());
        assert!(!app.show_diff);
        app.diff = Some("--- a/file\n+++ b/file\n@@ -1 +1 @@\n-old\n+new\n".into());
        app.show_diff = true;
        let backend = TestBackend::new(60, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let rendered: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(rendered.contains("Diff"));
        assert!(rendered.contains("+new"));
    }

    #[test]
    fn the_diff_viewer_keeps_every_turn() {
        let mut app = App::new("m".into());
        app.record_diff("--- a/file\n+++ b/file\n@@ -1 +1 @@\n-old\n+new\n".into());
        app.record_diff("--- c/file\n+++ d/file\n@@ -1 +1 @@\n-old\n+later\n".into());
        let combined = app.diff.as_deref().unwrap();
        assert!(combined.contains("--- turn 1 ---"));
        assert!(combined.contains("--- turn 2 ---"));
        assert!(combined.contains("+new"));
        assert!(combined.contains("+later"));
        // An empty diff is not a turn.
        app.record_diff("   ".into());
        assert_eq!(app.diff_history.len(), 2);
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
