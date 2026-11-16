use crate::provider::{ContentBlock, Message, Role};
use crate::tokenizer;
use crate::shim::db::models::Message as DbMessage;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct AgentContext {
    pub session_id: Uuid,

    pub system_brain: Option<String>,

    pub messages: Vec<Message>,

    pub tracked_files: Vec<TrackedFile>,

    pub token_count: usize,

    pub max_tokens: usize,

    pub provider_anchor: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct TrackedFile {
    pub id: Uuid,
    pub path: PathBuf,
    pub content: Option<String>,
    pub token_count: usize,
}

impl AgentContext {
    pub fn new(session_id: Uuid, max_tokens: usize) -> Self {
        Self {
            session_id,
            system_brain: None,
            messages: Vec::new(),
            tracked_files: Vec::new(),
            token_count: 0,
            max_tokens,
            provider_anchor: None,
        }
    }

    pub fn with_system_brain(mut self, prompt: String) -> Self {
        self.token_count += Self::estimate_tokens(&prompt);
        self.system_brain = Some(prompt);
        self
    }

    pub fn add_message(&mut self, message: Message) {
        let tokens = self.estimate_message_tokens(&message);
        self.token_count += tokens;
        self.messages.push(message);
    }

    pub fn from_db_messages(
        session_id: Uuid,
        db_messages: Vec<DbMessage>,
        max_tokens: usize,
    ) -> Self {
        let mut context = Self::new(session_id, max_tokens);

        for db_msg in db_messages {
            let has_content = !db_msg.content.is_empty();
            let has_thinking = db_msg
                .thinking
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty());
            if !has_content && !has_thinking {
                continue;
            }

            let role = match db_msg.role.as_str() {
                "user" => Role::User,
                "assistant" => Role::Assistant,
                "system" => Role::System,
                _ => Role::User,
            };

            let mut content: Vec<ContentBlock> = Vec::new();
            if role == Role::Assistant
                && has_thinking
                && let Some(thinking) = db_msg.thinking.as_deref()
            {
                content.push(ContentBlock::Thinking {
                    thinking: thinking.to_string(),
                    signature: None,
                });
            }
            if has_content {
                content.push(ContentBlock::Text {
                    text: db_msg.content,
                });
            }

            let message = Message { role, content };

            context.add_message(message);
        }

        context
    }

    pub fn track_file(&mut self, file: TrackedFile) {
        self.token_count += file.token_count;
        self.tracked_files.push(file);
    }

    pub fn would_exceed_limit(&self, additional_tokens: usize) -> bool {
        self.token_count + additional_tokens > self.max_tokens
    }

    pub(crate) fn estimate_message_tokens(&self, message: &Message) -> usize {
        let mut tokens = 0;

        for content in &message.content {
            match content {
                ContentBlock::Text { text } => {
                    tokens += Self::estimate_tokens(text);
                }
                ContentBlock::ToolUse { name, input, .. } => {
                    tokens += Self::estimate_tokens(name);
                    tokens += Self::estimate_tokens(&input.to_string());
                }
                ContentBlock::ToolResult { content, .. } => {
                    tokens += Self::estimate_tokens(content);
                }
                ContentBlock::Image { .. } => {
                    tokens += 1000;
                }
                ContentBlock::Thinking { thinking, .. } => {
                    tokens += Self::estimate_tokens(thinking);
                }
            }
        }

        tokens + 4
    }

    pub fn estimate_tokens(text: &str) -> usize {
        tokenizer::count_tokens(text)
    }

    pub fn estimate_tokens_static(message: &Message) -> usize {
        let mut tokens = 0;
        for content in &message.content {
            match content {
                ContentBlock::Text { text } => {
                    tokens += Self::estimate_tokens(text);
                }
                ContentBlock::ToolUse { name, input, .. } => {
                    tokens += Self::estimate_tokens(name);
                    tokens += Self::estimate_tokens(&input.to_string());
                }
                ContentBlock::ToolResult { content, .. } => {
                    tokens += Self::estimate_tokens(content);
                }
                ContentBlock::Image { .. } => {
                    tokens += 1000;
                }
                ContentBlock::Thinking { thinking, .. } => {
                    tokens += Self::estimate_tokens(thinking);
                }
            }
        }
        tokens + 4
    }

    pub fn effective_token_count(&self) -> usize {
        match self.provider_anchor {
            Some((reported, estimated_at_anchor)) => reported
                .saturating_add(self.token_count)
                .saturating_sub(estimated_at_anchor),
            None => self.token_count,
        }
    }

    pub fn record_provider_reported_tokens(&mut self, reported: usize) {
        self.provider_anchor = Some((reported, self.token_count));
    }

    pub fn usage_percentage(&self) -> f64 {
        (self.effective_token_count() as f64 / self.max_tokens as f64) * 100.0
    }

    pub(crate) fn is_orphaned_tool_result_msg(msg: &Message) -> bool {
        msg.role == Role::User
            && !msg.content.is_empty()
            && msg
                .content
                .iter()
                .all(|b| matches!(b, ContentBlock::ToolResult { .. }))
    }

    fn drop_leading_orphan_tool_results(&mut self) {
        while self
            .messages
            .first()
            .is_some_and(Self::is_orphaned_tool_result_msg)
        {
            let tokens = self.estimate_message_tokens(&self.messages[0]);
            self.token_count = self.token_count.saturating_sub(tokens);
            self.messages.remove(0);
        }
    }

    pub fn trim_to_fit(&mut self, required_space: usize) {
        while self.would_exceed_limit(required_space) && !self.messages.is_empty() {
            if let Some(first_msg) = self.messages.first() {
                let tokens = self.estimate_message_tokens(first_msg);
                self.token_count = self.token_count.saturating_sub(tokens);
                self.messages.remove(0);
            }
        }
        self.drop_leading_orphan_tool_results();
    }

    pub fn hard_truncate_to(&mut self, target_tokens: usize) {
        while self.token_count > target_tokens && self.messages.len() > 2 {
            let tokens = self.estimate_message_tokens(&self.messages[0]);
            self.token_count = self.token_count.saturating_sub(tokens);
            self.messages.remove(0);
        }
        self.drop_leading_orphan_tool_results();
    }

    pub(crate) fn delta_since_last_marker(&self) -> Vec<Message> {
        match self.last_marker_index() {
            Some(idx) => self.messages[idx + 1..].to_vec(),
            None => self.messages.clone(),
        }
    }

    pub(crate) fn compaction_scope(&self) -> CompactionScope {
        if self.last_marker_index().is_none() {
            return CompactionScope::FullWindow;
        }
        if self.segments_token_count() > self.max_tokens / 2 {
            CompactionScope::SegmentConsolidation
        } else {
            CompactionScope::DeltaSinceMarker
        }
    }

    pub(crate) fn segments_token_count(&self) -> usize {
        match self.last_marker_index() {
            Some(idx) => self.messages[..=idx]
                .iter()
                .map(|m| self.estimate_message_tokens(m))
                .sum(),
            None => 0,
        }
    }

    pub(crate) fn first_marker_index(&self) -> Option<usize> {
        self.messages
            .iter()
            .position(Self::is_compaction_marker_msg)
    }

    pub(crate) fn last_marker_index(&self) -> Option<usize> {
        self.messages
            .iter()
            .rposition(Self::is_compaction_marker_msg)
    }

    pub(crate) fn is_compaction_marker_msg(m: &Message) -> bool {
        m.role == Role::User
            && matches!(m.content.first(), Some(ContentBlock::Text { text })
                if text.starts_with(COMPACTION_MARKER_PREFIX))
    }

    pub(crate) fn compact_with_delta_summary(&mut self, summary: String) -> String {
        let Some(idx) = self.last_marker_index() else {
            return self.compact_with_summary(summary, 0);
        };
        self.messages.truncate(idx + 1);
        let marker_text = format!(
            "[CONTEXT COMPACTION — {SEGMENT_SENTINEL} This block summarises only the \
             messages since the previous compaction marker. The earlier frozen \
             segments above remain in force unchanged; do not re-derive or merge \
             them.]\n\n{summary}"
        );
        let summary_msg = Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: marker_text.clone(),
            }],
        };
        self.messages.push(summary_msg);
        self.recount_tokens_after_compaction();
        self.provider_anchor = None;
        marker_text
    }

    pub(crate) fn consolidate_segments(&mut self, summary: String) -> String {
        let Some(first) = self.first_marker_index() else {
            return self.compact_with_summary(summary, 0);
        };
        let last = self.last_marker_index().unwrap_or(first);
        let tail: Vec<Message> = self.messages.split_off(last + 1);
        self.messages.truncate(first);
        let marker_text = format!(
            "[CONTEXT COMPACTION — The session's accumulated compaction summaries \
             were consolidated into this single self-contained summary. It \
             replaces every earlier one; nothing before this point survives \
             except this marker.]\n\n{summary}"
        );
        let summary_msg = Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: marker_text.clone(),
            }],
        };
        self.messages.push(summary_msg);
        self.messages.extend(tail);
        self.recount_tokens_after_compaction();
        self.provider_anchor = None;
        marker_text
    }

    pub(crate) fn segment_marker_texts(&self) -> Vec<String> {
        self.messages
            .iter()
            .filter(|m| Self::is_compaction_marker_msg(m))
            .filter_map(|m| match m.content.first() {
                Some(ContentBlock::Text { text }) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn compaction_input(&self) -> (CompactionScope, Vec<Message>, usize) {
        let scope = self.compaction_scope();
        match scope {
            CompactionScope::FullWindow => (scope, self.messages.clone(), self.token_count),
            CompactionScope::DeltaSinceMarker => {
                let delta = self.delta_since_last_marker();
                let tokens = delta.iter().map(AgentContext::estimate_tokens_static).sum();
                (scope, delta, tokens)
            }
            CompactionScope::SegmentConsolidation => {
                let joined = self.segment_marker_texts().join("\n\n---\n\n");
                let messages = vec![Message::user(joined)];
                let tokens = messages
                    .iter()
                    .map(AgentContext::estimate_tokens_static)
                    .sum();
                (scope, messages, tokens)
            }
        }
    }

    fn recount_tokens_after_compaction(&mut self) {
        self.token_count = 0;
        if let Some(brain) = &self.system_brain {
            self.token_count += Self::estimate_tokens(brain);
        }
        for msg in &self.messages {
            self.token_count += self.estimate_message_tokens(msg);
        }
    }

    pub fn compact_with_summary(&mut self, summary: String, keep_token_budget: usize) -> String {
        let summary_tokens = Self::estimate_tokens(&summary) + 50;
        let available = keep_token_budget.saturating_sub(summary_tokens);
        let mut running = 0usize;
        let mut keep_count = 0usize;
        for msg in self.messages.iter().rev() {
            let t = self.estimate_message_tokens(msg);
            if running + t > available {
                break;
            }
            running += t;
            keep_count += 1;
        }
        if keep_token_budget > 0 {
            keep_count = keep_count.max(2.min(self.messages.len()));
        }
        let mut keep_start = self.messages.len().saturating_sub(keep_count);

        while keep_start < self.messages.len()
            && Self::is_orphaned_tool_result_msg(&self.messages[keep_start])
        {
            keep_start += 1;
        }

        let kept_messages: Vec<Message> = self.messages.drain(keep_start..).collect();

        self.messages.clear();

        let marker_text = format!(
            "[CONTEXT COMPACTION — The conversation was automatically compacted. \
             Below is a structured summary of everything before this point.]\n\n{}",
            summary
        );
        let summary_msg = Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: marker_text.clone(),
            }],
        };
        self.messages.push(summary_msg);

        self.messages.extend(kept_messages);

        self.token_count = 0;
        if let Some(brain) = &self.system_brain {
            self.token_count += Self::estimate_tokens(brain);
        }
        for msg in &self.messages {
            self.token_count += self.estimate_message_tokens(msg);
        }

        self.provider_anchor = None;
        marker_text
    }
}

pub(crate) const COMPACTION_MARKER_PREFIX: &str = "[CONTEXT COMPACTION";

pub(crate) const SEGMENT_SENTINEL: &str = "DELTA SEGMENT.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CompactionScope {
    FullWindow,
    DeltaSinceMarker,
    SegmentConsolidation,
}
