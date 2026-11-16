use crate::chat::{ChatEntry, CompactionState, Detail, WorkingState};
use crate::chrome::{conversation_detail_status, ChromeState};
use crate::editor::Editor;
use crate::session::TranscriptItem;
use crate::theme::Theme;
use crate::Line;

pub(crate) mod click;
pub(crate) mod editor_surface;
mod expansion;
mod flush;
mod frame;
mod geometry;
mod handoff;
mod layout;
pub(crate) mod lazy;
mod panels;
mod restyle;
mod rows;

use layout::EntryLayout;

pub const FULLSCREEN_MIN_TRANSCRIPT_ROWS: usize = 3;

#[derive(Debug, Clone)]
pub struct ShareLoader {
    pub message: String,
}

impl ShareLoader {
    #[must_use]
    pub fn new() -> Self {
        ShareLoader {
            message: "Creating gist...".to_string(),
        }
    }
}

impl Default for ShareLoader {
    fn default() -> Self {
        Self::new()
    }
}

pub struct AgentView {
    pub theme: Theme,
    pub code_block_indent: String,
    pub editor: Editor,
    pub chrome: ChromeState,
    pub queued: crate::queued::QueuedMessages,
    pub queue_selected: Option<crate::queued::QueueSelectionItem>,
    pub chat: Vec<ChatEntry>,
    pub pending_bash: Vec<crate::bash_card::BashExecutionCard>,
    pub detail: Detail,
    pub working: Option<WorkingState>,
    pub compaction: Option<CompactionState>,
    pub compaction_generation: u64,
    pub pulse_frame: usize,
    pub working_since: Option<std::time::Instant>,
    pub retry: Option<crate::chat::RetryState>,
    pub onboarding: Option<crate::onboarding::OnboardingScreen>,
    pub model_picker: Option<crate::model_picker::ModelPicker>,
    pub tree_selector: Option<crate::tree_selector::TreeSelector>,
    pub confirm: Option<crate::confirm::ConfirmPanel>,
    pub provider_auth: Option<crate::provider_auth::ProviderAuthSelector>,
    pub auth_panel: Option<crate::auth_panel::AuthPanel>,
    pub fork_selector: Option<crate::user_message_selector::UserMessageSelector>,
    pub(crate) choice_picker: Option<crate::choice_picker::ChoicePicker>,
    pub mcp_view: Option<crate::mcp_view::McpView>,
    pub factory_view: Option<crate::factory_view::FactoryView>,
    pub heartbeats_picker: Option<crate::heartbeats_picker::HeartbeatsPicker>,
    pub goal_panel: Option<crate::goal_surface::GoalPanel>,
    pub bash_view: Option<crate::bash_view::BashView>,
    pub share_loader: Option<ShareLoader>,
    pub reload_box: Option<String>,
    pub side_pane: Option<crate::side_question::SideQuestionPane>,
    pub settings_menu: Option<crate::settings_menu::SettingsMenu>,
    pub info_panel: Option<crate::info_panel::InfoPanel>,
    pub show_images: bool,
    pub show_hardware_cursor: bool,
    pub splash_suppressed: bool,
    pub(crate) older_history_loading: bool,
    pub(crate) scroll_top: usize,
    following: bool,
    pub(crate) last_max_scroll: usize,
    terminal_rows: u16,
    dock_cursor: Option<(usize, usize)>,
    pub(crate) window_rows: usize,
    pub(crate) window_shows_tail: bool,
    pub(crate) detail_transition: bool,
    pub(crate) hover_pos: Option<(usize, usize)>,
    entry_layout: Vec<[Option<EntryLayout>; 3]>,
    entry_heights: Vec<[Option<(bool, usize)>; 3]>,
    sparse_window: Option<lazy::SparseWindow>,
    sparse_enabled: bool,
    sparse_mutation: Option<(usize, usize)>,
    sparse_entries: std::collections::BTreeSet<usize>,
    pending_handoff: Option<handoff::LayoutHandoff>,
    pub(crate) handoff_seeds: u32,
    toggled_cards: std::collections::BTreeSet<usize>,
    md_caches:
        std::cell::RefCell<std::collections::HashMap<usize, crate::markdown::MarkdownBlockCache>>,
    pub(crate) layout_width: usize,
    layout_options: Option<layout::LayoutOptions>,
    flushed_frame: Vec<String>,
    pub(crate) frame_rows: usize,
    pub(crate) frame_links: Vec<crate::hyperlinks::LinkRange>,
    pub(crate) selection: crate::selection::SelectionState,
    pub(crate) selection_restyle: restyle::SelectionRestyle,
    pub(crate) click: click::ClickSurface,
    pub toasts: crate::toast::Toasts,
}

fn chunk_selection(
    selection: Option<((usize, usize), (usize, usize))>,
    source_line: usize,
    source_start: usize,
    text: &str,
) -> Option<(usize, usize)> {
    let ((start_line, start_col), (end_line, end_col)) = selection?;
    if source_line < start_line || source_line > end_line {
        return None;
    }
    let chunk_chars = text.chars().count();
    let lo = if source_line == start_line {
        start_col.saturating_sub(source_start)
    } else {
        0
    };
    let hi = if source_line == end_line {
        end_col.saturating_sub(source_start)
    } else {
        chunk_chars
    };
    let hi = hi.min(chunk_chars);
    let lo = lo.min(chunk_chars);
    (lo < hi).then_some((lo, hi))
}

impl AgentView {
    pub(super) fn is_compact_neighbor(entry: &ChatEntry) -> bool {
        matches!(
            entry,
            ChatEntry::Tool(_)
                | ChatEntry::AgentMessage(_)
                | ChatEntry::ShellCompletion(_)
                | ChatEntry::BashExecution(_)
        )
    }

    pub fn route_paste(&mut self, text: &str) -> bool {
        if let Some(picker) = self.model_picker.as_mut() {
            picker.paste(text);
            return true;
        }
        if let Some(picker) = self.choice_picker.as_mut() {
            picker.paste(text);
            return true;
        }
        if let Some(mcp) = self.mcp_view.as_mut() {
            mcp.paste(text);
            return true;
        }
        if let Some(selector) = self.tree_selector.as_mut() {
            selector.paste(text);
            return true;
        }
        if let Some(auth) = self.provider_auth.as_mut() {
            auth.paste(text);
            return true;
        }
        if let Some(menu) = self.settings_menu.as_mut() {
            menu.paste(text);
            return true;
        }
        if self.heartbeats_picker.is_some()
            || self.bash_view.is_some()
            || self.goal_panel.is_some()
            || self.info_panel.is_some()
            || self.fork_selector.is_some()
            || self.confirm.is_some()
            || self.share_loader.is_some()
            || self.reload_box.is_some()
            || self.auth_panel.is_some()
        {
            return true;
        }
        false
    }

    #[must_use]
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            code_block_indent: "  ".to_string(),
            editor: Editor::new(),
            chrome: ChromeState::default(),
            queued: crate::queued::QueuedMessages::default(),
            queue_selected: None,
            chat: Vec::new(),
            pending_bash: Vec::new(),
            detail: Detail::Overview,
            working: None,
            compaction: None,
            compaction_generation: 0,
            pulse_frame: 0,
            working_since: None,
            retry: None,
            onboarding: None,
            model_picker: None,
            tree_selector: None,
            confirm: None,
            provider_auth: None,
            auth_panel: None,
            fork_selector: None,
            choice_picker: None,
            mcp_view: None,
            factory_view: None,
            heartbeats_picker: None,
            goal_panel: None,
            bash_view: None,
            share_loader: None,
            reload_box: None,
            side_pane: None,
            settings_menu: None,
            info_panel: None,
            show_images: true,
            show_hardware_cursor: false,
            splash_suppressed: false,
            older_history_loading: false,
            scroll_top: 0,
            following: true,
            last_max_scroll: 0,
            terminal_rows: 24,
            dock_cursor: None,
            window_rows: 0,
            window_shows_tail: false,
            detail_transition: false,
            hover_pos: None,
            toasts: crate::toast::Toasts::default(),
            entry_layout: Vec::new(),
            entry_heights: Vec::new(),
            sparse_window: None,
            sparse_enabled: true,
            sparse_entries: std::collections::BTreeSet::new(),
            toggled_cards: std::collections::BTreeSet::new(),
            md_caches: std::cell::RefCell::new(std::collections::HashMap::new()),
            layout_width: 0,
            layout_options: None,
            flushed_frame: Vec::new(),
            frame_rows: 0,
            frame_links: Vec::new(),
            selection: crate::selection::SelectionState::default(),
            selection_restyle: restyle::SelectionRestyle::default(),
            sparse_mutation: None,
            pending_handoff: None,
            handoff_seeds: 0,
            click: click::ClickSurface::default(),
        }
    }

    pub fn terminal_rows(&self) -> u16 {
        self.terminal_rows
    }

    pub fn set_terminal_rows(&mut self, rows: u16) {
        self.terminal_rows = rows;
    }

    pub fn push_entry(&mut self, entry: ChatEntry) {
        self.pending_handoff = None;
        self.chat.push(entry);
        self.entry_layout.push([None, None, None]);
        self.sparse_note_append();
    }

    pub fn chat_len(&self) -> usize {
        self.chat.len()
    }

    pub fn pop_chat_entry(&mut self) -> Option<ChatEntry> {
        self.pending_handoff = None;
        let index = self.chat.len().checked_sub(1)?;
        if self.sparse_window_is_tail_anchored() && self.layout_width > 0 {
            let rows = self.count_entry_rows(index, self.layout_width);
            self.sparse_tail_delta(-(rows as isize), index);
        }
        self.md_caches.borrow_mut().remove(&index);
        self.sparse_entries.remove(&index);
        self.toggled_cards.remove(&index);
        self.entry_heights.pop();
        self.entry_layout.pop();
        self.chat.pop()
    }

    pub fn update_status_row(
        &mut self,
        index: usize,
        text: &str,
        kind: crate::chat::StatusKind,
    ) -> bool {
        self.prepare_entry_mutation(index);
        let Some(ChatEntry::Status {
            text: slot,
            kind: kind_slot,
        }) = self.chat.get_mut(index)
        else {
            return false;
        };
        *slot = text.to_string();
        *kind_slot = kind;
        self.mark_entry_stale(index);
        true
    }

    pub fn push(&mut self, item: TranscriptItem) {
        if let TranscriptItem::ToolResult {
            tool_call_id,
            tool_name,
            text,
            content,
            details,
            is_error,
        } = &item
        {
            let pending = self.chat.iter().rposition(|entry| {
                matches!(entry, ChatEntry::Tool(card) if card.id == *tool_call_id && card.result.is_none())
            });
            if let Some(index) = pending {
                self.prepare_entry_mutation(index);
                if let Some(ChatEntry::Tool(card)) = self.chat.get_mut(index) {
                    card.started = true;
                    let now = std::time::Instant::now();
                    card.started_at = Some(now);
                    card.ended_at = Some(now);
                    card.result = Some(crate::chat::ToolResultView {
                        content: if content.is_empty() {
                            vec![serde_json::json!({ "type": "text", "text": text })]
                        } else {
                            content.clone()
                        },
                        details: details.clone(),
                        is_error: *is_error,
                    });
                    card.result_partial = false;
                }
                self.mark_entry_stale(index);
                return;
            }
            let view = crate::chat::ToolResultView {
                content: if content.is_empty() {
                    vec![serde_json::json!({ "type": "text", "text": text })]
                } else {
                    content.clone()
                },
                details: details.clone(),
                is_error: *is_error,
            };
            self.push_entry(ChatEntry::Tool(Box::new(crate::chat::ToolCallCard {
                id: tool_call_id.clone(),
                name: tool_name.clone(),
                args: serde_json::Value::Null,
                started: true,
                result: Some(view),
                ..Default::default()
            })));
            return;
        }
        let mut entry = item_to_entry(item);
        if let ChatEntry::BashExecution(card) = &mut entry {
            card.suppress_leading_space =
                matches!(self.chat.last(), Some(ChatEntry::AgentMessage(_)));
        }
        self.push_entry(entry);
    }

    pub fn prepend_entries(&mut self, entries: Vec<ChatEntry>) {
        let count = entries.len();
        if count == 0 {
            return;
        }
        self.pending_handoff = None;
        let seam_before = if self.layout_width > 0 && !self.chat.is_empty() {
            self.count_entry_rows(0, self.layout_width)
        } else {
            0
        };
        self.reanchor_paused_window_for_prepend();
        let cursor_spacing_before = self.prepend_cursor_spacing(0);
        self.splice_chat(0..0, entries);
        self.note_prepended_entries(count, seam_before, cursor_spacing_before);
    }

    pub fn replace_entries(&mut self, range: std::ops::Range<usize>, entries: Vec<ChatEntry>) {
        self.pending_handoff = None;
        let width = self.layout_width;
        let follower = usize::from(range.end < self.chat.len());
        let rows = |view: &Self, from: usize, to: usize| -> usize {
            (from..to)
                .map(|index| view.count_entry_rows(index, width))
                .sum()
        };
        let before = if width > 0 {
            rows(self, range.start, range.end + follower)
        } else {
            0
        };
        let start = range.start;
        let inserted = entries.len();
        self.splice_chat(range, entries);
        if width > 0 {
            let after = rows(self, start, start + inserted + follower);
            self.sparse_tail_delta(after as isize - before as isize, start);
        }
    }

    pub fn drop_leading_entries(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        self.pending_handoff = None;
        self.reanchor_paused_window_for_prepend();
        self.splice_chat(0..count, Vec::new());
        self.note_dropped_entries(count);
    }

    fn splice_chat(&mut self, range: std::ops::Range<usize>, entries: Vec<ChatEntry>) {
        let inserted = entries.len();
        let removed = range.len();
        let shift = |index: usize| -> Option<usize> {
            if index < range.start {
                Some(index)
            } else if index < range.end {
                None
            } else {
                Some(index - removed + inserted)
            }
        };
        if let Some((index, rows)) = self.sparse_mutation {
            self.sparse_mutation = shift(index).map(|index| (index, rows));
        }
        {
            let mut caches = self.md_caches.borrow_mut();
            let shifted: std::collections::HashMap<usize, crate::markdown::MarkdownBlockCache> =
                caches
                    .drain()
                    .filter_map(|(index, cache)| Some((shift(index)?, cache)))
                    .collect();
            *caches = shifted;
        }
        self.sparse_entries = self
            .sparse_entries
            .iter()
            .filter_map(|i| shift(*i))
            .collect();
        self.toggled_cards = self
            .toggled_cards
            .iter()
            .filter_map(|i| shift(*i))
            .collect();
        self.entry_layout.splice(
            range.clone(),
            std::iter::repeat_n([None, None, None], inserted),
        );
        self.entry_heights.splice(
            range.clone(),
            std::iter::repeat_n([None, None, None], inserted),
        );
        self.chat.splice(range, entries);
    }

    pub(crate) fn visible_entries(&self) -> Option<(usize, usize)> {
        let entries = self
            .click
            .window_sections
            .iter()
            .map(|section| section.entry);
        Some((entries.clone().min()?, entries.max()?))
    }

    pub fn clear_chat(&mut self) {
        self.pending_handoff = None;
        self.sparse_enabled = true;
        self.sparse_entries.clear();
        self.toggled_cards.clear();
        self.sparse_window = None;
        self.chat.clear();
        self.entry_layout.clear();
        self.entry_heights.clear();
        self.md_caches.borrow_mut().clear();
        self.pending_bash.clear();
        self.older_history_loading = false;
    }

    pub fn prepare_entry_mutation(&mut self, index: usize) {
        self.pending_handoff = None;
        if self.sparse_window_is_tail_anchored() && self.layout_width > 0 {
            let rows = self.count_entry_rows(index, self.layout_width);
            self.sparse_mutation = Some((index, rows));
        }
    }

    pub fn mark_entry_stale(&mut self, index: usize) {
        self.pending_handoff = None;
        if let Some((pending, before)) = self.sparse_mutation.take() {
            if pending == index && self.layout_width > 0 {
                let after = self.count_entry_rows(index, self.layout_width);
                self.sparse_tail_delta(after as isize - before as isize, index);
            }
        }
        if let Some(slot) = self.entry_layout.get_mut(index) {
            *slot = [None, None, None];
        }
        if let Some(slot) = self.entry_heights.get_mut(index) {
            *slot = [None, None, None];
        }
        for (offset, entry) in self.chat.iter().enumerate().skip(index + 1) {
            if matches!(
                entry,
                ChatEntry::AgentMessage(_) | ChatEntry::ShellCompletion(_) | ChatEntry::Tool(_)
            ) {
                if let Some(slot) = self.entry_layout.get_mut(offset) {
                    *slot = [None, None, None];
                }
                if let Some(slot) = self.entry_heights.get_mut(offset) {
                    *slot = [None, None, None];
                }
            }
        }
    }

    fn detail_label(&self) -> String {
        let key = self
            .editor
            .keybindings()
            .first_key("app.tools.expand")
            .map(|key| crate::keybindings::format_key_text(&key))
            .unwrap_or_default();
        conversation_detail_status(
            self.detail.tool_output_expanded(),
            self.detail.show_thinking(),
            &key,
        )
    }

    pub fn scroll_by(&mut self, delta: isize) {
        if let Some(window) = &mut self.sparse_window {
            window.scroll_by(delta);
            self.following = window.at_tail();
            return;
        }
        let base = if self.following {
            self.last_max_scroll
        } else {
            self.scroll_top
        };
        self.scroll_top = (base as isize + delta).max(0) as usize;
        self.following = self.scroll_top >= self.last_max_scroll;
        if self.following {
            self.scroll_top = self.last_max_scroll;
        }
    }

    pub fn scroll_to_top(&mut self) {
        if self.has_selection() {
            self.resolve_sparse_geometry();
        }
        self.sparse_window = Some(lazy::SparseWindow::top(self.detail, self.layout_width));
        self.scroll_top = 0;
        self.following = self.chat.is_empty();
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.has_selection() {
            self.resolve_sparse_geometry();
        }
        self.sparse_window = None;
        self.scroll_top = self.last_max_scroll;
        self.following = true;
    }

    pub fn follow(&mut self) {
        self.sparse_window = None;
        self.following = true;
    }

    pub fn page_size(&self) -> usize {
        self.window_rows.saturating_sub(1).max(1)
    }

    pub fn is_following(&self) -> bool {
        self.following
    }

    pub fn scroll_info(&mut self) -> ScrollInfo {
        self.resolve_sparse_geometry();
        ScrollInfo {
            following: self.following,
            lines_above: self.scroll_top,
            lines_below: self.last_max_scroll.saturating_sub(self.scroll_top),
        }
    }

    pub fn render_transcript(&mut self, width: usize) -> Vec<Line> {
        let layout = self.layout_pass(width);
        self.transcript_window(&layout, 0, usize::MAX)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollInfo {
    pub following: bool,
    pub lines_above: usize,
    pub lines_below: usize,
}

fn item_to_entry(item: TranscriptItem) -> ChatEntry {
    match item {
        TranscriptItem::UserMessage { text } => ChatEntry::User { text },
        TranscriptItem::SystemNote { text } => ChatEntry::Status {
            text,
            kind: crate::chat::StatusKind::Info,
        },
        TranscriptItem::Assistant {
            blocks,
            has_tool_calls,
        } => ChatEntry::Assistant(Box::new(crate::chat::AssistantMessage {
            blocks,
            has_tool_calls,
            streaming: false,
            error: None,
            aborted: false,
        })),
        TranscriptItem::ToolCall {
            id,
            name,
            arguments,
        } => ChatEntry::Tool(Box::new(crate::chat::ToolCallCard {
            id,
            name,
            args: serde_json::from_str(&arguments).unwrap_or(serde_json::Value::Null),
            started: false,
            ..Default::default()
        })),
        TranscriptItem::ToolResult {
            tool_call_id,
            tool_name,
            text,
            content,
            details,
            is_error,
        } => ChatEntry::Tool(Box::new(crate::chat::ToolCallCard {
            id: tool_call_id,
            name: tool_name,
            args: serde_json::Value::Null,
            started: true,
            result: Some(crate::chat::ToolResultView {
                content: if content.is_empty() {
                    vec![serde_json::json!({ "type": "text", "text": text })]
                } else {
                    content
                },
                details,
                is_error,
            }),
            ..Default::default()
        })),
        TranscriptItem::BashExecution {
            command,
            output,
            exit_code,
            cancelled,
            truncated,
            full_output_path,
            excluded,
        } => {
            let mut card = crate::bash_card::BashExecutionCard::settled(&command, excluded);
            card.append_output(&output);
            card.set_complete(exit_code, cancelled, truncated, full_output_path);
            ChatEntry::BashExecution(Box::new(card))
        }
        TranscriptItem::ModelChange { model_id, .. } => ChatEntry::Status {
            text: format!("\u{2699} {model_id}"),
            kind: crate::chat::StatusKind::Info,
        },
        TranscriptItem::CustomRow { entry } => entry,
    }
}

#[cfg(test)]
mod prepend_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod chunk_selection_tests {
    use super::chunk_selection;

    #[test]
    fn wrapped_chunks_on_fully_covered_lines_highlight_to_their_end() {
        let sel = Some(((0, 10), (2, 5)));
        let range = chunk_selection(sel, 1, 20, "wrapped text");
        assert_eq!(range, Some((0, 12)), "the whole chunk highlights");
        let range = chunk_selection(sel, 2, 0, "abcde");
        assert_eq!(range, Some((0, 5)));
        let range = chunk_selection(sel, 2, 6, "fgh");
        assert_eq!(range, None);
        let range = chunk_selection(sel, 0, 0, "01234567890123456789");
        assert_eq!(range, Some((10, 20)));
        let range = chunk_selection(sel, 0, 10, "0123456789");
        assert_eq!(
            range,
            Some((0, 10)),
            "the selection starts at this chunk's start"
        );
        let range = chunk_selection(sel, 0, 5, "01234");
        assert_eq!(range, None, "the selection starts after this chunk ends");
    }
}
