use crate::provider::{ProviderStream, StopReason};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use uuid::Uuid;

use super::builder::AgentService;

pub(super) type Result<T> = super::super::error::Result<T>;

#[derive(Debug, Clone)]
pub struct ToolApprovalInfo {
    pub session_id: Uuid,
    pub tool_name: String,
    pub tool_description: String,
    pub tool_input: Value,
    pub capabilities: Vec<String>,
}

pub type ApprovalCallback = Arc<
    dyn Fn(ToolApprovalInfo) -> Pin<Box<dyn Future<Output = Result<(bool, bool)>> + Send>>
        + Send
        + Sync,
>;

#[derive(Debug, Clone)]
pub enum ProgressEvent {
    Thinking,
    ToolStarted {
        tool_name: String,
        tool_input: Value,
        tool_call_id: String,
    },
    ToolCompleted {
        tool_name: String,
        tool_input: Value,
        success: bool,
        summary: String,
        tool_call_id: String,
    },
    DetachedTaskStarted {
        task_id: String,
        label: String,
    },
    DetachedTaskFinished {
        task_id: String,
        label: String,
        success: bool,
        elapsed_secs: f32,
    },
    IntermediateText {
        text: String,
        reasoning: Option<String>,
    },
    QueuedUserMessage {
        text: String,
    },
    StreamingChunk {
        text: String,
    },
    Compacting {
        usage_pct: f64,
        predicted: Option<std::time::Duration>,
    },
    CompactionSummary {
        summary: String,
        before_pct: f64,
        after_pct: f64,
        elapsed: std::time::Duration,
    },
    BuildLine(String),
    RestartReady {
        status: String,
        binary_path: Option<std::path::PathBuf>,
    },
    TokenCount(usize),
    ReasoningChunk {
        text: String,
    },
    SelfHealingAlert {
        message: String,
    },
    StripStreamedContent {
        bytes: usize,
        reason: String,
    },
    ProviderSwitched {
        from_name: String,
        from_model: String,
        to_name: String,
        to_model: String,
        reason: String,
    },
    RetryAttempt {
        attempt: u32,
        max: u32,
        reason: String,
    },
    SuggestedOptions(Vec<crate::tools::suggest_options::SuggestionItem>),
}

pub type ProgressCallback = Arc<dyn Fn(Uuid, ProgressEvent) + Send + Sync>;

#[derive(Debug, Clone)]
pub enum ChannelSessionEvent {
    ProcessingStarted(uuid::Uuid),
    Updated(uuid::Uuid),
    ProcessingFinished(uuid::Uuid),
    TitleUpdated(uuid::Uuid, String),
}

pub type SudoCallback = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = Result<Option<String>>> + Send>> + Send + Sync,
>;

pub type SshPasswordCallback = SudoCallback;

pub type MessageQueueCallback = Arc<
    dyn Fn(Uuid) -> Pin<Box<dyn Future<Output = Option<QueuedUserMessage>> + Send>> + Send + Sync,
>;

pub type MessageEnqueueCallback = Arc<dyn Fn(Uuid, QueuedUserMessage) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOrigin {
    BackgroundTask,
    SessionNotify,
    SubAgent,
    Recovery,
    Ingress,
    Other,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BgTaskMeta {
    #[serde(default)]
    pub task_id: String,
    pub success: bool,
    pub label: String,
    pub elapsed_secs: f32,
    pub tail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingOrigin {
    User,
    System,
}

impl PendingOrigin {
    pub fn as_db_str(self) -> &'static str {
        match self {
            PendingOrigin::User => "user",
            PendingOrigin::System => "system",
        }
    }

    pub fn from_db_str(value: &str) -> Self {
        match value {
            "system" => PendingOrigin::System,
            _ => PendingOrigin::User,
        }
    }
}

#[derive(Debug, Clone)]
pub struct QueuedUserMessage {
    pub context_text: String,
    pub display_text: String,
    pub origin: PushOrigin,
    pub bg_meta: Option<BgTaskMeta>,
}

impl QueuedUserMessage {
    pub fn plain(text: String) -> Self {
        Self {
            context_text: text.clone(),
            display_text: text,
            origin: PushOrigin::Other,
            bg_meta: None,
        }
    }

    pub fn system(context: String, display: String) -> Self {
        Self {
            context_text: context,
            display_text: display,
            origin: PushOrigin::Other,
            bg_meta: None,
        }
    }

    pub fn join(msgs: &[Self]) -> Option<Self> {
        if msgs.is_empty() {
            return None;
        }
        let join_on = |f: fn(&Self) -> &str| msgs.iter().map(f).collect::<Vec<_>>().join("\n");
        Some(Self {
            context_text: join_on(|m| m.context_text.as_str()),
            display_text: join_on(|m| m.display_text.as_str()),
            origin: msgs[0].origin,
            bg_meta: msgs[0].bg_meta.clone(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct AgentResponse {
    pub message_id: Uuid,

    pub content: String,

    pub stop_reason: Option<StopReason>,

    pub usage: crate::provider::TokenUsage,

    pub context_tokens: u32,

    pub tokens_per_second: Option<f64>,

    pub cost: f64,

    pub model: String,

    pub provider_name: String,

    pub started_on_session_provider: bool,
}

pub struct AgentStreamResponse {
    pub session_id: Uuid,

    pub message_id: Uuid,

    pub stream: ProviderStream,

    pub model: String,
}

impl AgentService {
    pub(super) fn extract_text_from_response(
        response: &crate::provider::LLMResponse,
    ) -> String {
        let mut text = String::new();

        for content in &response.content {
            if let crate::provider::ContentBlock::Text { text: t } = content
                && !t.trim().is_empty()
            {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(t);
            }
        }

        text
    }

    pub(crate) fn extract_title_candidate(
        response: &crate::provider::LLMResponse,
    ) -> String {
        let from_text = Self::clean_auto_title(&Self::extract_text_from_response(response));
        if !from_text.is_empty() {
            return from_text;
        }
        for content in &response.content {
            if let crate::provider::ContentBlock::Thinking { thinking, .. } = content {
                let cand = pluck_title_from_thinking(thinking);
                let cleaned = Self::clean_auto_title(&cand);
                if !cleaned.is_empty() {
                    return cleaned;
                }
            }
        }
        String::new()
    }

    pub(crate) fn strip_channel_preamble(input: &str) -> String {
        const PREAMBLE_PREFIXES: &[&str] = &[
            "[Channel:",
            "[Reaction directive:",
            "[Recent group history",
            "[Recent channel history",
            "[Telegram group",
            "[Telegram DM",
            "[Discord",
            "[Slack",
            "[WhatsApp",
            "[Trello",
            "[System:",
        ];

        let mut s = input.trim_start();
        loop {
            if !PREAMBLE_PREFIXES.iter().any(|p| s.starts_with(p)) {
                break;
            }
            let mut depth = 0i32;
            let mut end: Option<usize> = None;
            for (i, ch) in s.char_indices() {
                match ch {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(i + ch.len_utf8());
                            break;
                        }
                    }
                    _ => {}
                }
            }
            match end {
                Some(pos) => s = s[pos..].trim_start(),
                None => break,
            }
        }
        s.to_string()
    }

    pub(crate) fn clean_auto_title(raw: &str) -> String {
        let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
        if trimmed.is_empty() {
            return String::new();
        }
        let char_count = trimmed.chars().count();
        if char_count > 60 {
            trimmed.chars().take(60).collect()
        } else {
            trimmed.to_string()
        }
    }

    pub(crate) fn is_default_channel_title(title: &str) -> bool {
        if title == "New Chat" {
            return true;
        }

        if let Some(rest) = title.strip_prefix("Telegram: ") {
            return rest.starts_with("DM ") && rest.contains('(') && rest.contains(')');
        }

        if let Some(rest) = title.strip_prefix("Discord: ") {
            return rest.starts_with('#');
        }

        if let Some(rest) = title.strip_prefix("Slack: ") {
            return rest.starts_with('#');
        }

        false
    }

    pub(crate) fn extract_channel_prefix(title: &str) -> &str {
        let prefixes = [
            "Telegram: ",
            "Discord: ",
            "Slack: ",
            "WhatsApp: ",
            "Trello: ",
        ];
        for prefix in prefixes.iter() {
            if title.starts_with(prefix) {
                return prefix;
            }
        }
        ""
    }

    pub(crate) fn extract_chat_id_suffix(title: &str) -> &str {
        if let Some(pos) = title.rfind("[chat:") {
            let suffix = &title[pos..];
            if suffix.ends_with(']') {
                return suffix;
            }
        }
        ""
    }
}

fn pluck_title_from_thinking(thinking: &str) -> String {
    let trimmed = thinking.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    for delim in ['"', '\''] {
        let mut last: Option<String> = None;
        let mut chars = trimmed.char_indices();
        while let Some((start, c)) = chars.next() {
            if c != delim {
                continue;
            }
            for (end, c2) in chars.by_ref() {
                if c2 == delim {
                    let inner = &trimmed[start + delim.len_utf8()..end];
                    if !inner.trim().is_empty() && inner.chars().count() <= 60 {
                        last = Some(inner.trim().to_string());
                    }
                    break;
                }
            }
        }
        if let Some(s) = last {
            return s;
        }
    }

    let mut sentences: Vec<&str> = trimmed
        .split(['.', '!', '?', '\n'])
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    while let Some(last) = sentences.pop() {
        if last.chars().count() <= 60 {
            return last.to_string();
        }
    }
    String::new()
}
