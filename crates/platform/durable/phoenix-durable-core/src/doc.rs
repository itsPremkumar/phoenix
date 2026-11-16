use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DOC_AGENT: &str = "px.agent";
pub const DOC_PROVIDER: &str = "px.provider";
pub const DOC_LIVE: &str = "px.live";
pub const DOC_INBOX: &str = "px.inbox";
pub const DOC_USAGE: &str = "px.usage";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum History {
    Latest,
    Rewindable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForkPolicy {
    Initial,
    Current,
    AsOf,
}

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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub tools_remove: Vec<String>,
    #[serde(default)]
    pub tools_loaded: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboxDoc {
    #[serde(default)]
    pub items: Vec<InboxItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxItem {
    pub submission_id: String,
    pub mode: String,
}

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
