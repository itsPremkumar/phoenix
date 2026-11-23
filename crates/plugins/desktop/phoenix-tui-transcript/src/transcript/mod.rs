use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Notice(String),
    User(String),
    Assistant(String),
    Tool { name: String, detail: String },
    Plan(String),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    pub id: String,
    pub tool: String,
    pub detail: String,
}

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

    pub fn by_name(name: &str) -> Option<Theme> {
        Theme::ALL
            .iter()
            .find(|(candidate, _)| *candidate == name)
            .map(|(_, theme)| *theme)
    }

    pub fn names() -> Vec<&'static str> {
        Theme::ALL.iter().map(|(name, _)| *name).collect()
    }
}

pub struct App {
    pub rows: Vec<Row>,
    pub composer: String,
    pub status: String,
    pub model: String,
    pub pending_approval: Option<PendingApproval>,
    pub should_quit: bool,
    pub requested_model: Option<String>,
    pub insights_request: Option<Option<String>>,
    pub known_models: Vec<String>,
    pub streaming: Option<String>,
    pub scroll: usize,
    pub diff: Option<String>,
    pub diff_history: Vec<String>,
    pub show_diff: bool,
    pub theme: Theme,
    pub keymap: Keymap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    pub newline: String,
    pub send: String,
    pub page_up: String,
    pub page_down: String,
    pub toggle_diff: String,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Newline,
    Send,
    PageUp,
    PageDown,
    ToggleDiff,
    Quit,
}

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
            name if named.is_none() => named = Some(name.to_owned()),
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

    pub fn configure(&mut self, theme: Option<&str>, keymap: &[(String, String)]) {
        if let Some(theme) = theme.and_then(Theme::by_name) {
            self.theme = theme;
        }
        self.keymap.apply(keymap);
    }

    pub fn set_known_models(&mut self, models: Vec<String>) {
        self.known_models = models;
    }

    pub fn take_requested_model(&mut self) -> Option<String> {
        self.requested_model.take()
    }

    pub fn take_insights_request(&mut self) -> Option<Option<String>> {
        self.insights_request.take()
    }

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

    pub fn submit(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        match line {
            "/quit" | "/exit" => {
                self.should_quit = true;
                None
            }
            "/clear" => {
                self.rows.clear();
                self.rows.push(Row::Notice("Transcript cleared.".into()));
                None
            }
            "/help" => {
                self.rows.push(Row::Notice(
                    "commands: /help, /clear, /model [name], /insights [run], /approvals, /diff, \
                     /quit. Ctrl-C interrupts the active turn; y/n answers a pending approval."
                        .into(),
                ));
                None
            }
            "/insights" => {
                self.insights_request = Some(None);
                None
            }
            other if other.starts_with("/insights ") => {
                let run = other.trim_start_matches("/insights ").trim();
                self.insights_request = Some(if run.is_empty() {
                    None
                } else {
                    Some(run.to_string())
                });
                None
            }
            "/model" => {
                self.rows
                    .push(Row::Notice(format!("model: {}", self.model)));
                None
            }
            other if other.starts_with("/model ") => {
                let name = other.trim_start_matches("/model ").trim();
                match self.switch_model(name) {
                    Ok(()) => self
                        .rows
                        .push(Row::Notice(format!("model: {}", self.model))),
                    Err(error) => self.rows.push(Row::Error(error)),
                }
                None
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
                None
            }
            "/approvals" => {
                self.rows.push(Row::Notice(match &self.pending_approval {
                    Some(approval) => format!("pending: {} {}", approval.tool, approval.detail),
                    None => "no pending approval".into(),
                }));
                None
            }
            other if other.starts_with('/') => {
                self.rows
                    .push(Row::Error(format!("unknown command `{other}`; try /help")));
                None
            }
            other => {
                self.rows.push(Row::User(other.to_string()));
                Some(other.to_string())
            }
        }
    }
}

pub struct TerminalRestoreGuard {
    restore: Option<Box<dyn FnOnce() + Send>>,
}

impl TerminalRestoreGuard {
    pub fn new() -> Self {
        Self {
            restore: Some(Box::new(ratatui::restore)),
        }
    }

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
        keymap.apply(&[("quit".to_string(), "not a key".to_string())]);
        assert_eq!(
            keymap.binding(KeyAction::Quit),
            (KeyCode::Char('c'), KeyModifiers::CONTROL)
        );
    }
}
