//! Documents — typed JSON state stored beside the transcript, changed only
//! inside commits. Built-in kinds use the reserved `px.` prefix.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DOC_AGENT: &str = "px.agent";
pub const DOC_PROVIDER: &str = "px.provider";
pub const DOC_LIVE: &str = "px.live";
pub const DOC_INBOX: &str = "px.inbox";
pub const DOC_USAGE: &str = "px.usage";

/// How much history a document keeps. `Rewindable` enables fork `AsOf` and
/// `snapshot_as_of`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum History {
    Latest,
    Rewindable,
}

/// What a forked conversation starts with for this document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForkPolicy {
    Initial,
    Current,
    AsOf,
}

/// Static specification of a document kind.
#[derive(Clone)]
pub struct DocSpec {
    pub kind: &'static str,
    pub version: u32,
    pub history: History,
    pub fork: ForkPolicy,
    pub initial: Value,
}

impl DocSpec {
    pub fn latest(kind: &'static str, initial: Value) -> Self {
        Self {
            kind,
            version: 1,
            history: History::Latest,
            fork: ForkPolicy::Current,
            initial,
        }
    }
}

/// The per-conversation agent configuration stored in `px.agent`.
/// Absent fields mean "host default"; `null` in stored JSON clears to default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    /// Extensions the conversation selects (names resolved against the Registry).
    #[serde(default)]
    pub extensions: Vec<String>,
    /// Tool names removed from the model's offer (scripts keep access).
    #[serde(default)]
    pub tools_remove: Vec<String>,
    /// Deferred tools loaded via `tool_search` (recorded so they survive compaction).
    #[serde(default)]
    pub tools_loaded: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// Environment hint — never a security boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: String,
    pub model_id: String,
}

/// The queued-inputs document (`px.inbox`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboxDoc {
    #[serde(default)]
    pub items: Vec<InboxItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxItem {
    pub submission_id: String,
    /// `steer` joins the current run at the next tool-round boundary;
    /// `follow_up` starts (or waits for) the next run.
    pub mode: String,
}

/// The usage document (`px.usage`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageDoc {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub requests: u64,
}

impl UsageDoc {
    pub fn add(&mut self, input: u64, output: u64) {
        self.input_tokens += input;
        self.output_tokens += output;
        self.requests += 1;
    }
}

/// Built-in document specs. All are `Latest` history except `px.agent`, which
/// is rewindable so forks can take the agent as of a fork entry.
pub fn builtin_doc_specs() -> Vec<DocSpec> {
    vec![
        DocSpec {
            kind: DOC_AGENT,
            version: 1,
            history: History::Rewindable,
            fork: ForkPolicy::AsOf,
            initial: serde_json::to_value(AgentConfig::default()).expect("agent doc"),
        },
        DocSpec {
            kind: DOC_PROVIDER,
            version: 1,
            history: History::Latest,
            fork: ForkPolicy::Initial,
            initial: serde_json::json!({}),
        },
        DocSpec {
            kind: DOC_LIVE,
            version: 1,
            history: History::Latest,
            fork: ForkPolicy::Initial,
            initial: serde_json::json!({}),
        },
        DocSpec {
            kind: DOC_INBOX,
            version: 1,
            history: History::Latest,
            fork: ForkPolicy::Initial,
            initial: serde_json::to_value(InboxDoc::default()).expect("inbox doc"),
        },
        DocSpec {
            kind: DOC_USAGE,
            version: 1,
            history: History::Latest,
            fork: ForkPolicy::Initial,
            initial: serde_json::to_value(UsageDoc::default()).expect("usage doc"),
        },
    ]
}
