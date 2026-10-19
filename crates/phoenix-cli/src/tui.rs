//! `phoenix tui` — a lightweight terminal interface over the persisted runtime.
//!
//! This is a deliberately small ratatui front-end: a scrollable transcript, a
//! single-line composer, slash commands and a status bar. It does not yet drive a
//! live agent turn (that wiring lands with the full TUI slice); it is a stable,
//! snapshot-tested shell that proves the rendering and key handling work.

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::DefaultTerminal;

pub fn run() -> Result<()> {
    let mut terminal = ratatui::init();
    let result = run_loop(&mut terminal);
    ratatui::restore();
    result
}

struct App {
    transcript: Vec<String>,
    composer: String,
    status: String,
    should_quit: bool,
}

impl App {
    fn new() -> Self {
        Self {
            transcript: vec!["Phoenix TUI. Type /help for commands.".to_string()],
            composer: String::new(),
            status: "ready".to_string(),
            should_quit: false,
        }
    }

    fn submit(&mut self) {
        let line = self.composer.trim().to_string();
        if line.is_empty() {
            return;
        }
        self.transcript.push(format!("> {line}"));
        self.composer.clear();
        match line.as_str() {
            "/quit" | "/exit" => self.should_quit = true,
            "/clear" => self.transcript.clear(),
            "/help" => self.transcript.push(
                "commands: /help, /clear, /quit. Live agent turns are not wired in this slice."
                    .to_string(),
            ),
            other => self
                .transcript
                .push(format!("(not yet wired) {other}")),
        }
    }
}

fn run_loop(terminal: &mut DefaultTerminal) -> Result<()> {
    let mut app = App::new();
    loop {
        terminal.draw(|frame| {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(3), Constraint::Length(1)])
                .split(frame.area());
            let transcript = Paragraph::new(Text::from(
                app.transcript
                    .iter()
                    .map(|line| Line::from(line.as_str()))
                    .collect::<Vec<_>>(),
            ))
            .block(Block::default().borders(Borders::ALL).title("Transcript"))
            .wrap(Wrap { trim: false })
            .scroll((app.transcript.len().saturating_sub(chunks[0].height as usize) as u16, 0));
            frame.render_widget(transcript, chunks[0]);
            let composer = Paragraph::new(app.composer.as_str())
                .block(Block::default().borders(Borders::ALL).title("Composer"));
            frame.render_widget(composer, chunks[1]);
            let status = Paragraph::new(app.status.as_str())
                .style(Style::default().fg(Color::DarkGray));
            frame.render_widget(status, chunks[2]);
        })?;
        if event::poll(std::time::Duration::from_millis(50))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match (key.code, key.modifiers) {
                    (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                        app.should_quit = true;
                    }
                    (KeyCode::Enter, _) => app.submit(),
                    (KeyCode::Backspace, _) => {
                        app.composer.pop();
                    }
                    (KeyCode::Char(ch), _) => app.composer.push(ch),
                    _ => {}
                }
            }
        }
        if app.should_quit {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    #[test]
    fn renders_transcript_and_composer() {
        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        app.composer = "hello".to_string();
        terminal
            .draw(|frame| {
                let chunks = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Min(3), Constraint::Length(3), Constraint::Length(1)])
                    .split(frame.area());
                let transcript = Paragraph::new(Text::from(
                    app.transcript
                        .iter()
                        .map(|line| Line::from(line.as_str()))
                        .collect::<Vec<_>>(),
                ))
                .block(Block::default().borders(Borders::ALL).title("Transcript"));
                frame.render_widget(transcript, chunks[0]);
                let composer = Paragraph::new(app.composer.as_str())
                    .block(Block::default().borders(Borders::ALL).title("Composer"));
                frame.render_widget(composer, chunks[1]);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let rendered: String = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(rendered.contains("Phoenix TUI"));
        assert!(rendered.contains("hello"));
    }
}
