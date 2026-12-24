mod geometry;
pub(crate) use geometry::{assistant_row_count, user_block_row_count};

use crate::snapshot::RetryStartReason;
use crate::theme::{Theme, ThemeBg, ThemeColor};
use crate::width::str_width;
use crate::{Line, Span};
use ratatui::style::{Modifier, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Overview,
    Details,
    All,
}

impl Detail {
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Detail::Overview => Detail::Details,
            Detail::Details => Detail::All,
            Detail::All => Detail::Overview,
        }
    }

    #[must_use]
    pub fn show_thinking(self) -> bool {
        !matches!(self, Detail::Overview)
    }

    #[must_use]
    pub fn tool_output_expanded(self) -> bool {
        matches!(self, Detail::All)
    }

    #[must_use]
    pub fn edit_diffs_expanded(self) -> bool {
        !matches!(self, Detail::Overview)
    }

    #[must_use]
    pub fn wire_name(self) -> &'static str {
        match self {
            Detail::Overview => "overview",
            Detail::Details => "details",
            Detail::All => "all",
        }
    }

    #[must_use]
    pub fn from_wire_name(name: &str) -> Self {
        match name {
            "details" => Detail::Details,
            "all" => Detail::All,
            _ => Detail::Overview,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StatusKind {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChatEntry {
    Status {
        text: String,
        kind: StatusKind,
    },
    User {
        text: String,
    },
    SlashCommand {
        text: String,
    },
    CompactionSummary {
        summary: String,
        tokens_before: u64,
        custom_instructions: Option<String>,
    },
    Assistant(Box<AssistantMessage>),
    Tool(Box<ToolCallCard>),
    AgentMessage(Box<crate::custom_message::AgentMessageRow>),
    SkillInvocation(Box<crate::custom_message::SkillInvocationRow>),
    InjectedPrompt(Box<crate::custom_message::InjectedPromptRow>),
    BashExecution(Box<crate::bash_card::BashExecutionCard>),
    ShellCompletion(Box<crate::custom_message::ShellCompletionRow>),
    RefinementOutcome(Box<crate::custom_message::RefinementOutcomeRow>),
    CustomPanel(Box<crate::custom_message::CustomPanelRow>),
}

pub use crate::compaction_row::{
    render_compaction_loader, render_compaction_summary, CompactionReason, CompactionState,
};
pub use crate::tool_card::{render_tool_card, ToolCallCard, ToolResultView};

#[derive(Debug, Clone, PartialEq)]
pub struct AssistantMessage {
    pub blocks: Vec<MessageBlock>,
    pub has_tool_calls: bool,
    pub streaming: bool,
    pub error: Option<String>,
    pub aborted: bool,
}

impl AssistantMessage {
    #[must_use]
    pub fn has_trailing_space(&self, detail: Detail, preceded_by_tool_activity: bool) -> bool {
        let has_visible_content = self.blocks.iter().any(|block| match block {
            MessageBlock::Thinking(text) => detail.show_thinking() && !text.trim().is_empty(),
            MessageBlock::Text(text) => !text.trim().is_empty(),
        });
        self.has_tool_calls && (has_visible_content || self.aborted || !preceded_by_tool_activity)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MessageBlock {
    Thinking(String),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkingState {
    pub activity: &'static str,
    pub message: Option<String>,
    pub download: bool,
    pub tokens: u64,
    pub elapsed_secs: u64,
}

#[must_use]
pub fn live_abort_text(retry_attempt: u32, elapsed_secs: Option<u64>) -> String {
    let elapsed_suffix = elapsed_secs
        .map(|secs| format!(" \u{00b7} {}", format_working_elapsed(secs)))
        .unwrap_or_default();
    if retry_attempt > 0 {
        format!(
            "Aborted after {retry_attempt} retry attempt{}{elapsed_suffix}",
            if retry_attempt > 1 { "s" } else { "" }
        )
    } else {
        format!("Operation aborted{elapsed_suffix}")
    }
}

#[must_use]
pub fn format_working_elapsed(total_secs: u64) -> String {
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    if total_mins == 0 {
        return format!("{secs}s");
    }
    if hours == 0 {
        return format!("{mins}m {secs:02}s");
    }
    let days = hours / 24;
    if days == 0 {
        return format!("{hours}h {mins:02}m {secs:02}s");
    }
    format!("{days}d {:02}h {mins:02}m {secs:02}s", hours % 24)
}

impl WorkingState {
    #[must_use]
    pub fn label(&self) -> String {
        if let Some(message) = &self.message {
            return format!("{message} {}", format_working_elapsed(self.elapsed_secs));
        }
        let mut parts = vec![self.activity.to_string()];
        parts.push(format_working_elapsed(self.elapsed_secs));
        if self.tokens > 0 {
            parts.push(format!(
                "{} {} tokens",
                if self.download {
                    "\u{2193}"
                } else {
                    "\u{2191}"
                },
                crate::chrome::format_token_count(self.tokens)
            ));
        }
        parts.join(" \u{00b7} ")
    }
}

pub(crate) const LOADER_FRAMES: [&str; 10] = [
    "\u{280b}", "\u{2819}", "\u{2839}", "\u{2838}", "\u{283c}", "\u{2834}", "\u{2826}", "\u{2827}",
    "\u{2807}", "\u{280f}",
];

pub const WORKING_ICON_FRAMES: [&str; 4] = ["\u{25c7}", "\u{25c8}", "\u{25c6}", "\u{25c8}"];

#[must_use]
pub fn working_icon_frame(frame: usize) -> &'static str {
    WORKING_ICON_FRAMES[frame % WORKING_ICON_FRAMES.len()]
}

fn spacer() -> Line {
    Vec::new()
}

pub(crate) fn pad_to(line: Line, width: usize, base: Style) -> Line {
    let used: usize = line.iter().map(|s| str_width(&s.content)).sum();
    let mut out = line;
    if used < width {
        out.push(Span::styled(" ".repeat(width - used), base));
    }
    out
}

#[must_use]
pub fn render_text_rows(text: &str, style: Style, width: usize) -> Vec<Line> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let content_width = width.saturating_sub(2).max(1);
    let wrapped = crate::width::wrap_text(text, content_width);
    let row_count = wrapped.len();
    let mut out = Vec::new();
    for (index, line) in wrapped.into_iter().enumerate() {
        let mut row: Line = vec![Span::raw(" ")];
        let styled: Line = line
            .into_iter()
            .map(|span| Span::styled(span.content, style))
            .collect();
        row.extend(styled);
        let padding_style = if index + 1 < row_count {
            style
        } else {
            Style::default()
        };
        out.push(pad_to(row, width, padding_style));
    }
    if out.is_empty() {
        out.push(vec![Span::styled(" ".repeat(width), Style::default())]);
    }
    out
}

#[must_use]
pub fn render_user_block(
    text: &str,
    theme: &Theme,
    code_block_indent: &str,
    width: usize,
) -> Vec<Line> {
    let mut md = crate::markdown::MarkdownStyle::from_theme(theme);
    md.code_block_indent = code_block_indent.to_string();
    render_user_block_with_style(text, theme, &md, width)
}

pub(crate) fn render_user_block_with_style(
    text: &str,
    theme: &Theme,
    md: &crate::markdown::MarkdownStyle,
    width: usize,
) -> Vec<Line> {
    let bg = theme.bg_style(ThemeBg::UserMessageBg);
    let content_width = width.saturating_sub(4).max(1);
    let body = theme.fg_style(ThemeColor::UserMessageText);
    let mask = geometry::user_mask(text);
    let rendered = crate::markdown::render_markdown(&mask.text, content_width, md);
    let mut rows: Vec<Line> = Vec::new();
    let blank = vec![Span::styled(" ".repeat(width), bg)];
    rows.push(blank.clone());
    if rendered.is_empty() {
        let row = vec![
            Span::styled("  ".to_string(), bg),
            Span::styled(String::new(), body),
        ];
        rows.push(pad_to(row, width, bg));
    }
    for line in rendered {
        let mut row: Line = vec![Span::styled("  ".to_string(), bg)];
        let restyled: Line = line
            .into_iter()
            .map(|span| {
                let mut style = bg.patch(body);
                if span.style.add_modifier.contains(Modifier::UNDERLINED) {
                    style = style.add_modifier(Modifier::UNDERLINED);
                }
                if span.style.fg == md.link_url.fg {
                    style = style.patch(md.link_url);
                }
                Span::styled(span.content, style)
            })
            .collect();
        row.extend(mask.restore_line(theme, &restyled));
        rows.push(pad_to(row, width, bg));
    }
    rows.push(blank);
    if let Some(first) = rows.first_mut() {
        crate::osc133::mark_start(first);
    }
    if let Some(last) = rows.last_mut() {
        crate::osc133::mark_end(last);
    }
    rows
}

pub fn render_assistant(
    message: &AssistantMessage,
    detail: Detail,
    theme: &Theme,
    code_block_indent: &str,
    width: usize,
    preceded_by_tool_activity: bool,
    cache: &mut crate::markdown::MarkdownBlockCache,
) -> Vec<Line> {
    let mut md = crate::markdown::MarkdownStyle::from_theme(theme);
    md.code_block_indent = code_block_indent.to_string();
    render_assistant_with_style(
        message,
        detail,
        theme,
        &md,
        width,
        preceded_by_tool_activity,
        cache,
    )
}

pub(crate) fn render_assistant_with_style(
    message: &AssistantMessage,
    detail: Detail,
    theme: &Theme,
    md: &crate::markdown::MarkdownStyle,
    width: usize,
    preceded_by_tool_activity: bool,
    cache: &mut crate::markdown::MarkdownBlockCache,
) -> Vec<Line> {
    let visible_blocks = geometry::visible_blocks(message, detail);
    let has_visible_content = !visible_blocks.is_empty();
    let mut out: Vec<Line> = Vec::new();
    if has_visible_content {
        out.push(spacer());
    }
    for (index, block) in visible_blocks.iter().enumerate() {
        match block {
            MessageBlock::Text(text) => {
                out.extend(render_markdown_block(text, md, width, cache));
            }
            MessageBlock::Thinking(text) => {
                out.extend(render_thinking_block(text, theme, md, width, cache));
                if index + 1 < visible_blocks.len() {
                    out.push(spacer());
                }
            }
        }
    }
    if let Some(error) = &message.error {
        out.push(spacer());
        let merged = crate::error_summary::format_inline_login_recovery_message(error);
        out.extend(crate::error_summary::render_collapsible_error(
            merged.as_deref().unwrap_or(error),
            None,
            detail.tool_output_expanded(),
            ThemeColor::Error,
            theme,
            width,
        ));
    }
    if geometry::trailing_space(message, has_visible_content, preceded_by_tool_activity) {
        out.push(spacer());
    }
    if !message.has_tool_calls {
        if let Some(first) = out.first_mut() {
            crate::osc133::mark_start(first);
        }
        if let Some(last) = out.last_mut() {
            crate::osc133::mark_end(last);
        }
    }
    out
}

pub(crate) fn render_markdown_block(
    text: &str,
    md: &crate::markdown::MarkdownStyle,
    width: usize,
    cache: &mut crate::markdown::MarkdownBlockCache,
) -> Vec<Line> {
    let content_width = width.saturating_sub(2).max(1);
    let rendered =
        crate::markdown::render_markdown_tagged(text.trim(), content_width, md, "", cache);
    let mut out = Vec::new();
    for line in rendered {
        let mut row: Line = vec![Span::styled(" ".to_string(), Style::default())];
        row.extend(line);
        out.push(pad_to(row, width, Style::default()));
    }
    out
}

fn render_thinking_block(
    text: &str,
    theme: &Theme,
    md: &crate::markdown::MarkdownStyle,
    width: usize,
    cache: &mut crate::markdown::MarkdownBlockCache,
) -> Vec<Line> {
    let md = geometry::thinking_style(md, theme);
    let content_width = width.saturating_sub(2).max(1);
    let rendered = crate::markdown::render_markdown_tagged(
        text.trim(),
        content_width,
        &md,
        geometry::THINKING_CACHE_TAG,
        cache,
    );
    let mut out = Vec::new();
    for line in rendered {
        let mut row: Line = vec![Span::raw(" ")];
        row.extend(line);
        out.push(pad_to(row, width, Style::default()));
    }
    out
}

#[must_use]
pub fn render_loader(
    working: &WorkingState,
    frame: usize,
    theme: &Theme,
    width: usize,
) -> Vec<Line> {
    let accent = theme.fg_style(ThemeColor::Accent);
    let muted = theme.fg_style(ThemeColor::Muted);
    let spinner = LOADER_FRAMES[frame % LOADER_FRAMES.len()];
    let message = working.label();
    let mut row: Line = vec![Span::styled(" ".to_string(), Style::default())];
    row.push(Span::styled(spinner.to_string(), accent));
    if !message.is_empty() {
        row.push(Span::raw(" ".to_string()));
        row.push(Span::styled(message, muted));
    }
    vec![spacer(), pad_to(row, width, Style::default())]
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetryState {
    pub attempt: u32,
    pub max_attempts: u32,
    pub ends_at: std::time::Instant,
    pub error_message: String,
    pub reason: RetryStartReason,
}

impl RetryState {
    #[must_use]
    pub fn seconds_left(&self) -> u64 {
        self.ends_at
            .saturating_duration_since(std::time::Instant::now())
            .as_secs()
    }

    fn message(&self) -> String {
        match &self.reason {
            RetryStartReason::Quick => format!(
                "{} — retrying ({}/{}) in {}s...",
                self.error_message,
                self.attempt,
                self.max_attempts,
                self.seconds_left()
            ),
            RetryStartReason::Backup { backup_model } => format!(
                "Primary model unavailable ({}) — retrying on backup model {backup_model}...",
                self.error_message
            ),
        }
    }
}

#[must_use]
pub fn render_retry(retry: &RetryState, frame: usize, theme: &Theme, width: usize) -> Vec<Line> {
    let muted = theme.fg_style(ThemeColor::Muted);
    let spinner = LOADER_FRAMES[frame % LOADER_FRAMES.len()];
    let message = retry.message();
    let mut row: Line = vec![Span::styled(" ".to_string(), Style::default())];
    row.push(Span::styled(spinner.to_string(), muted));
    row.push(Span::raw(" ".to_string()));
    row.push(Span::styled(message, muted));
    vec![spacer(), pad_to(row, width, Style::default())]
}

#[cfg(test)]
mod tests;
