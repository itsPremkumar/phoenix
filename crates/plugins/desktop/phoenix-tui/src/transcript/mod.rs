//! The interactive transcript surface: rows, composer, status bar, themes,
//! keymap, and the pending-approval prompt state.
//!
//! This is the presentation state a terminal driver renders and mutates; it
//! knows nothing about the host runtime. A driver (today `phoenix tui`'s event
//! loop in the CLI) owns an [`App`], feeds it submitted lines and streamed
//! events, and draws it with [`draw`] on every frame. The [`App`] fields are
//! the driver's state: the module keeps the slash-command vocabulary and
//! rendering, the driver keeps input, sessions, and approvals.

use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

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
    pub fn render(&self, theme: Theme) -> Line<'static> {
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
///
/// The fields are the driver's state: the terminal driver reads and mutates
/// them between frames, while [`App::submit`] owns the slash-command
/// vocabulary that must never reach the model.
pub struct App {
    pub rows: Vec<Row>,
    pub composer: String,
    pub status: String,
    pub model: String,
    pub pending_approval: Option<PendingApproval>,
    pub should_quit: bool,
    /// A model the operator asked for with `/model`; the turn loop applies it to the runner
    /// before the next turn. The TUI cannot specialise the runner itself.
    pub requested_model: Option<String>,
    /// Whether `/insights` asked for a usage report, optionally scoped to one run id. The
    /// event loop owns the store, so it renders the report instead of the App.
    pub insights_request: Option<Option<String>>,
    /// The model ids and aliases `/model` accepts. An empty list accepts any name, which is
    /// only the case in tests and in a configuration with no `[[models]]`.
    pub known_models: Vec<String>,
    /// The text of the assistant row that is currently streaming.
    pub streaming: Option<String>,
    /// How far the transcript is scrolled back from the tail (`0` is the tail).
    pub scroll: usize,
    /// The last turn's diff, shown in the diff pane.
    pub diff: Option<String>,
    /// Every turn's diff, oldest first. The pane shows all of them with a turn header, so a
    /// review after several turns does not lose the earlier changes.
    pub diff_history: Vec<String>,
    /// Whether the diff pane is visible.
    pub show_diff: bool,
    /// The colours in use.
    pub theme: Theme,
    /// The keymap: the action bound to a key.
    pub keymap: Keymap,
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

    /// The key an action fires on. A configured binding that does not parse
    /// falls back to the action's default, so a typo can never strand an
    /// action.
    pub fn binding(
        &self,
        action: KeyAction,
    ) -> (crossterm::event::KeyCode, crossterm::event::KeyModifiers) {
        let (default, configured) = match action {
            KeyAction::Newline => ("alt+enter", &self.newline),
            KeyAction::Send => ("enter", &self.send),
            KeyAction::PageUp => ("pageup", &self.page_up),
            KeyAction::PageDown => ("pagedown", &self.page_down),
            KeyAction::ToggleDiff => ("ctrl+d", &self.toggle_diff),
            KeyAction::Quit => ("ctrl+c", &self.quit),
        };
        parse_binding(configured)
            .unwrap_or_else(|| parse_binding(default).expect("the default bindings parse"))
    }
}

/// The actions an operator can rebind through `[tui] keymap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// Insert a line break in the composer.
    Newline,
    /// Send the composer.
    Send,
    /// Scroll the transcript one page back.
    PageUp,
    /// Scroll the transcript one page forward.
    PageDown,
    /// Toggle the diff pane.
    ToggleDiff,
    /// Quit (or interrupt the active turn).
    Quit,
}

/// Parse a key binding like `ctrl+d`, `alt+enter`, `shift+tab`, `pageup`, or a
/// single character.
pub fn parse_binding(
    binding: &str,
) -> Option<(crossterm::event::KeyCode, crossterm::event::KeyModifiers)> {
    use crossterm::event::{KeyCode, KeyModifiers};
    let mut modifiers = KeyModifiers::empty();
    let mut named: Option<String> = None;
    for part in binding.split('+') {
        let normalized = part.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "ctrl" | "control" => modifiers |= KeyModifiers::CONTROL,
            "alt" => modifiers |= KeyModifiers::ALT,
            "shift" => modifiers |= KeyModifiers::SHIFT,
            "super" | "cmd" | "meta" => modifiers |= KeyModifiers::SUPER,
            name if named.is_none() => named = Some(name.to_string()),
            _ => return None,
        }
    }
    let name = named?;
    let code = match name.as_str() {
        "enter" | "return" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "backspace" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "pageup" | "page-up" | "pgup" => KeyCode::PageUp,
        "pagedown" | "page-down" | "pgdn" => KeyCode::PageDown,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "space" => KeyCode::Char(' '),
        "f1" => KeyCode::F(1),
        "f2" => KeyCode::F(2),
        "f3" => KeyCode::F(3),
        "f4" => KeyCode::F(4),
        "f5" => KeyCode::F(5),
        "f6" => KeyCode::F(6),
        "f7" => KeyCode::F(7),
        "f8" => KeyCode::F(8),
        "f9" => KeyCode::F(9),
        "f10" => KeyCode::F(10),
        "f11" => KeyCode::F(11),
        "f12" => KeyCode::F(12),
        single if single.chars().count() == 1 => {
            KeyCode::Char(single.chars().next().expect("one character"))
        }
        _ => return None,
    };
    Some((code, modifiers))
}

impl App {
    pub fn new(model: String) -> Self {
        Self {
            rows: vec![Row::Notice(
                "Phoenix TUI. Enter sends a turn; /help lists commands.".into(),
            )],
            composer: String::new(),
            status: "ready".into(),
            model,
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
    pub fn record_diff(&mut self, diff: String) {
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

/// Restore the terminal when the guard's scope unwinds, including through a
/// panic.
///
/// `ratatui::init` installs its own panic hook; this guard is the second line
/// of defense for every other exit path a driver can take (a returned error, a
/// panic in a drop path, an early bail). The default restore is
/// [`ratatui::restore`]; tests inject a counting closure.
pub struct TerminalRestoreGuard {
    restore: Option<Box<dyn FnOnce() + Send>>,
}

impl TerminalRestoreGuard {
    /// Guard the current scope with the standard ratatui restore.
    pub fn new() -> Self {
        Self {
            restore: Some(Box::new(ratatui::restore)),
        }
    }

    /// Guard the scope with a caller-supplied restore (test seam).
    #[cfg(test)]
    fn with_restore(restore: Box<dyn FnOnce() + Send>) -> Self {
        Self {
            restore: Some(restore),
        }
    }
}

impl Default for TerminalRestoreGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TerminalRestoreGuard {
    fn drop(&mut self) {
        if let Some(restore) = self.restore.take() {
            restore();
        }
    }
}

/// Render the terminal interface.
pub fn draw(frame: &mut ratatui::Frame, app: &App) {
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
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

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
        assert!(
            app.rows
                .iter()
                .any(|row| matches!(row, Row::Notice(text) if text.contains("/insights")))
        );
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

    #[test]
    fn the_restore_guard_runs_on_panic_unwinding() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let restores = Arc::new(AtomicUsize::new(0));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let restores = Arc::clone(&restores);
            let _guard = TerminalRestoreGuard::with_restore(Box::new(move || {
                restores.fetch_add(1, Ordering::SeqCst);
            }));
            panic!("the interactive loop unwound");
        }));
        assert!(result.is_err());
        assert_eq!(
            restores.load(Ordering::SeqCst),
            1,
            "the guard restores exactly once during the unwind"
        );
    }

    #[test]
    fn the_restore_guard_runs_on_a_normal_drop() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let restores = Arc::new(AtomicUsize::new(0));
        {
            let restores = Arc::clone(&restores);
            let _guard = TerminalRestoreGuard::with_restore(Box::new(move || {
                restores.fetch_add(1, Ordering::SeqCst);
            }));
        }
        assert_eq!(restores.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn bindings_parse_modifiers_named_keys_and_characters() {
        use crossterm::event::{KeyCode, KeyModifiers};
        assert_eq!(
            parse_binding("ctrl+d"),
            Some((KeyCode::Char('d'), KeyModifiers::CONTROL))
        );
        assert_eq!(
            parse_binding("alt+enter"),
            Some((KeyCode::Enter, KeyModifiers::ALT))
        );
        assert_eq!(
            parse_binding("ctrl+shift+tab"),
            Some((KeyCode::Tab, KeyModifiers::CONTROL | KeyModifiers::SHIFT))
        );
        assert_eq!(
            parse_binding("pageup"),
            Some((KeyCode::PageUp, KeyModifiers::empty()))
        );
        assert_eq!(
            parse_binding("enter"),
            Some((KeyCode::Enter, KeyModifiers::empty()))
        );
        assert_eq!(
            parse_binding("j"),
            Some((KeyCode::Char('j'), KeyModifiers::empty()))
        );
        assert_eq!(parse_binding(""), None);
        assert_eq!(parse_binding("ctrl+alt+enter+j"), None);
        assert_eq!(parse_binding("notakey"), None);
    }

    #[test]
    fn the_default_bindings_match_the_documented_keys() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let keymap = Keymap::default();
        assert_eq!(
            keymap.binding(KeyAction::Quit),
            (KeyCode::Char('c'), KeyModifiers::CONTROL)
        );
        assert_eq!(
            keymap.binding(KeyAction::ToggleDiff),
            (KeyCode::Char('d'), KeyModifiers::CONTROL)
        );
        assert_eq!(
            keymap.binding(KeyAction::PageUp),
            (KeyCode::PageUp, KeyModifiers::empty())
        );
        assert_eq!(
            keymap.binding(KeyAction::PageDown),
            (KeyCode::PageDown, KeyModifiers::empty())
        );
        assert_eq!(
            keymap.binding(KeyAction::Newline),
            (KeyCode::Enter, KeyModifiers::ALT)
        );
        assert_eq!(
            keymap.binding(KeyAction::Send),
            (KeyCode::Enter, KeyModifiers::empty())
        );
    }

    #[test]
    fn a_configured_binding_replaces_the_default_and_a_typo_falls_back() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let mut keymap = Keymap::default();
        keymap.apply(&[("quit".to_string(), "ctrl+q".to_string())]);
        assert_eq!(
            keymap.binding(KeyAction::Quit),
            (KeyCode::Char('q'), KeyModifiers::CONTROL)
        );
        // An unparseable override falls back to the default, never to nothing.
        keymap.apply(&[("quit".to_string(), "not a key".to_string())]);
        assert_eq!(
            keymap.binding(KeyAction::Quit),
            (KeyCode::Char('c'), KeyModifiers::CONTROL)
        );
    }
}
