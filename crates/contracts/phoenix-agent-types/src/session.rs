use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ai::{
    AssistantMessage, ServiceTier, ToolResultMessage, Usage, UserContent, UserMessage,
};
use crate::JsonMap;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitContext {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHeader {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(deserialize_with = "deserialize_session_id")]
    pub id: String,
    pub timestamp: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rlm_depth: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitContext>,
    #[serde(flatten)]
    pub rest: JsonMap,
}

fn deserialize_session_id<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    let id = String::deserialize(deserializer)?;
    if matches!(id.as_str(), "" | "." | "..") || id.contains(['/', '\\', ':']) {
        return Err(serde::de::Error::invalid_value(
            serde::de::Unexpected::Str(&id),
            &"a session id that is a single file name",
        ));
    }
    Ok(id)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BashExecutionMessage {
    pub command: String,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    pub cancelled: bool,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_output_path: Option<String>,
    pub timestamp: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_from_context: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomMessage {
    pub custom_type: String,
    pub content: UserContent,
    pub display: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    pub timestamp: u64,
    #[serde(flatten)]
    pub rest: JsonMap,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchSummaryMessage {
    pub summary: String,
    pub from_id: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionSummaryMessage {
    pub summary: String,
    pub tokens_before: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retained_message_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_state_fingerprint: Option<String>,
    pub timestamp: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "camelCase")]
pub enum AgentMessage {
    User(UserMessage),
    Assistant(AssistantMessage),
    ToolResult(ToolResultMessage),
    BashExecution(BashExecutionMessage),
    Custom(CustomMessage),
    BranchSummary(BranchSummaryMessage),
    CompactionSummary(CompactionSummaryMessage),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionMessageEntry {
    pub message: AgentMessage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThinkingLevelChangeEntry {
    pub thinking_level: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceTierChangeEntry {
    #[serde(default, deserialize_with = "deserialize_nullable_service_tier")]
    pub service_tier: Option<ServiceTier>,
}

fn deserialize_nullable_service_tier<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ServiceTier>, D::Error> {
    let value: Option<ServiceTier> = Option::deserialize(deserializer)?;
    Ok(value)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChangeEntry {
    pub provider: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionEntry {
    pub summary: String,
    pub first_kept_entry_id: String,
    pub tokens_before: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_hook: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_state_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchSummaryEntry {
    pub from_id: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_hook: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEntry {
    pub custom_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(flatten)]
    pub rest: JsonMap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildUsageOrigin {
    SpawnTask,
    AgentMessage,
    DirectUser,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildUsageAttributionEntry {
    pub target_id: String,
    pub child_usage: Usage,
    pub aggregate_usage: Usage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<ChildUsageOrigin>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelEntry {
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfoEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub status: SessionStateStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStateStatus {
    Active,
    Archived,
    Crash,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStateEntry {
    pub state: SessionState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStateEntry {
    pub git: GitContext,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStartedEntry {
    pub tool_call_id: String,
    pub tool_name: String,
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolProgressEntry {
    pub tool_call_id: String,
    pub tool_name: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomMessageEntry {
    pub custom_type: String,
    pub content: UserContent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    pub display: bool,
    #[serde(flatten)]
    pub rest: JsonMap,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum FileEntry {
    #[serde(rename = "session")]
    Header {
        #[serde(flatten)]
        header: SessionHeader,
    },
    Message {
        message: AgentMessage,
        #[serde(flatten)]
        base: EntryBase,
    },
    ToolStarted {
        #[serde(flatten)]
        payload: ToolStartedEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ToolProgress {
        #[serde(flatten)]
        payload: ToolProgressEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ThinkingLevelChange {
        #[serde(flatten)]
        payload: ThinkingLevelChangeEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ServiceTierChange {
        #[serde(flatten)]
        payload: ServiceTierChangeEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ModelChange {
        #[serde(flatten)]
        payload: ModelChangeEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    Compaction {
        #[serde(flatten)]
        payload: CompactionEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    BranchSummary {
        #[serde(flatten)]
        payload: BranchSummaryEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    Custom {
        #[serde(flatten)]
        payload: CustomEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ChildUsageAttributed {
        #[serde(flatten)]
        payload: ChildUsageAttributionEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    Label {
        #[serde(flatten)]
        payload: LabelEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    SessionInfo {
        #[serde(flatten)]
        payload: SessionInfoEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    SessionState {
        #[serde(flatten)]
        payload: SessionStateEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    GitState {
        #[serde(flatten)]
        payload: GitStateEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    CustomMessage {
        #[serde(flatten)]
        payload: CustomMessageEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    Unknown {
        #[serde(flatten)]
        rest: JsonMap,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum KnownFileEntry {
    #[serde(rename = "session")]
    Header {
        #[serde(flatten)]
        header: SessionHeader,
    },
    Message {
        message: AgentMessage,
        #[serde(flatten)]
        base: EntryBase,
    },
    ToolStarted {
        #[serde(flatten)]
        payload: ToolStartedEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ToolProgress {
        #[serde(flatten)]
        payload: ToolProgressEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ThinkingLevelChange {
        #[serde(flatten)]
        payload: ThinkingLevelChangeEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ServiceTierChange {
        #[serde(flatten)]
        payload: ServiceTierChangeEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ModelChange {
        #[serde(flatten)]
        payload: ModelChangeEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    Compaction {
        #[serde(flatten)]
        payload: CompactionEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    BranchSummary {
        #[serde(flatten)]
        payload: BranchSummaryEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    Custom {
        #[serde(flatten)]
        payload: CustomEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    ChildUsageAttributed {
        #[serde(flatten)]
        payload: ChildUsageAttributionEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    Label {
        #[serde(flatten)]
        payload: LabelEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    SessionInfo {
        #[serde(flatten)]
        payload: SessionInfoEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    SessionState {
        #[serde(flatten)]
        payload: SessionStateEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    GitState {
        #[serde(flatten)]
        payload: GitStateEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
    CustomMessage {
        #[serde(flatten)]
        payload: CustomMessageEntry,
        #[serde(flatten)]
        base: EntryBase,
    },
}

impl From<KnownFileEntry> for FileEntry {
    fn from(entry: KnownFileEntry) -> Self {
        match entry {
            KnownFileEntry::Header { header } => Self::Header { header },
            KnownFileEntry::Message { message, base } => Self::Message { message, base },
            KnownFileEntry::ToolStarted { payload, base } => Self::ToolStarted { payload, base },
            KnownFileEntry::ToolProgress { payload, base } => Self::ToolProgress { payload, base },
            KnownFileEntry::ThinkingLevelChange { payload, base } => {
                Self::ThinkingLevelChange { payload, base }
            }
            KnownFileEntry::ServiceTierChange { payload, base } => {
                Self::ServiceTierChange { payload, base }
            }
            KnownFileEntry::ModelChange { payload, base } => Self::ModelChange { payload, base },
            KnownFileEntry::Compaction { payload, base } => Self::Compaction { payload, base },
            KnownFileEntry::BranchSummary { payload, base } => {
                Self::BranchSummary { payload, base }
            }
            KnownFileEntry::Custom { payload, base } => Self::Custom { payload, base },
            KnownFileEntry::ChildUsageAttributed { payload, base } => {
                Self::ChildUsageAttributed { payload, base }
            }
            KnownFileEntry::Label { payload, base } => Self::Label { payload, base },
            KnownFileEntry::SessionInfo { payload, base } => Self::SessionInfo { payload, base },
            KnownFileEntry::SessionState { payload, base } => Self::SessionState { payload, base },
            KnownFileEntry::GitState { payload, base } => Self::GitState { payload, base },
            KnownFileEntry::CustomMessage { payload, base } => {
                Self::CustomMessage { payload, base }
            }
        }
    }
}

impl<'de> Deserialize<'de> for FileEntry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        match KnownFileEntry::deserialize(&value) {
            Ok(entry) => Ok(FileEntry::from(entry)),
            Err(_) => match value {
                Value::Object(rest) => Ok(FileEntry::Unknown { rest }),
                other => Err(<D::Error as serde::de::Error>::custom(format!(
                    "session entry must be a JSON object, got {other}"
                ))),
            },
        }
    }
}

impl FileEntry {
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        let base = match self {
            FileEntry::Header { header } => return Some(&header.id),
            FileEntry::Unknown { rest } => {
                return rest.get("id").and_then(|v| v.as_str());
            }
            FileEntry::Message { base, .. }
            | FileEntry::ToolStarted { base, .. }
            | FileEntry::ToolProgress { base, .. }
            | FileEntry::ThinkingLevelChange { base, .. }
            | FileEntry::ServiceTierChange { base, .. }
            | FileEntry::ModelChange { base, .. }
            | FileEntry::Compaction { base, .. }
            | FileEntry::BranchSummary { base, .. }
            | FileEntry::Custom { base, .. }
            | FileEntry::ChildUsageAttributed { base, .. }
            | FileEntry::Label { base, .. }
            | FileEntry::SessionInfo { base, .. }
            | FileEntry::SessionState { base, .. }
            | FileEntry::GitState { base, .. }
            | FileEntry::CustomMessage { base, .. } => base,
        };
        base.id.as_deref()
    }

    #[must_use]
    pub fn parent_id(&self) -> Option<&str> {
        let base = match self {
            FileEntry::Header { .. } => return None,
            FileEntry::Unknown { rest } => {
                return rest.get("parentId").and_then(|v| v.as_str());
            }
            FileEntry::Message { base, .. }
            | FileEntry::ToolStarted { base, .. }
            | FileEntry::ToolProgress { base, .. }
            | FileEntry::ThinkingLevelChange { base, .. }
            | FileEntry::ServiceTierChange { base, .. }
            | FileEntry::ModelChange { base, .. }
            | FileEntry::Compaction { base, .. }
            | FileEntry::BranchSummary { base, .. }
            | FileEntry::Custom { base, .. }
            | FileEntry::ChildUsageAttributed { base, .. }
            | FileEntry::Label { base, .. }
            | FileEntry::SessionInfo { base, .. }
            | FileEntry::SessionState { base, .. }
            | FileEntry::GitState { base, .. }
            | FileEntry::CustomMessage { base, .. } => Some(base),
        };
        base?.parent_id.as_deref()
    }

    #[must_use]
    pub fn timestamp(&self) -> &str {
        let base = match self {
            FileEntry::Header { header } => return header.timestamp.as_str(),
            FileEntry::Unknown { rest } => {
                return rest
                    .get("timestamp")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
            }
            FileEntry::Message { base, .. }
            | FileEntry::ToolStarted { base, .. }
            | FileEntry::ToolProgress { base, .. }
            | FileEntry::ThinkingLevelChange { base, .. }
            | FileEntry::ServiceTierChange { base, .. }
            | FileEntry::ModelChange { base, .. }
            | FileEntry::Compaction { base, .. }
            | FileEntry::BranchSummary { base, .. }
            | FileEntry::Custom { base, .. }
            | FileEntry::ChildUsageAttributed { base, .. }
            | FileEntry::Label { base, .. }
            | FileEntry::SessionInfo { base, .. }
            | FileEntry::SessionState { base, .. }
            | FileEntry::GitState { base, .. }
            | FileEntry::CustomMessage { base, .. } => base,
        };
        base.timestamp.as_deref().unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryBase {
    pub id: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(flatten)]
    pub rest: JsonMap,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(json: &str) -> FileEntry {
        serde_json::from_str(json).expect("deserialize entry")
    }

    fn assert_roundtrips(json: &str) {
        let original: Value = serde_json::from_str(json).unwrap();
        let out = serde_json::to_string(&entry(json)).expect("serialize entry");
        let reparsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(original, reparsed, "round trip changed the value: {out}");
    }

    #[test]
    fn unknown_entry_type_is_preserved_verbatim() {
        let json = r#"{"type":"request_started","request_id":"r","session_id":"s"}"#;
        let FileEntry::Unknown { rest } = entry(json) else {
            panic!("expected an Unknown entry");
        };
        assert_eq!(rest.get("request_id").and_then(Value::as_str), Some("r"));
        assert_roundtrips(json);
    }

    #[test]
    fn unknown_entry_keeps_tree_fields() {
        let json = r#"{"type":"future_kind","id":"f1","parentId":"p1","timestamp":"2026-01-01T00:00:00.000Z"}"#;
        let parsed = entry(json);
        assert_eq!(parsed.id(), Some("f1"));
        assert_eq!(parsed.parent_id(), Some("p1"));
        assert_eq!(parsed.timestamp(), "2026-01-01T00:00:00.000Z");
        assert_roundtrips(json);
    }

    #[test]
    fn malformed_known_entry_degrades_to_unknown_verbatim() {
        let json = r#"{"type":"model_change","id":"m1","provider":123,"modelId":null}"#;
        let FileEntry::Unknown { rest } = entry(json) else {
            panic!("expected an Unknown entry");
        };
        assert_eq!(
            rest.get("type").and_then(Value::as_str),
            Some("model_change")
        );
        assert_roundtrips(json);
    }

    #[test]
    fn non_object_entry_is_rejected() {
        assert!(serde_json::from_str::<FileEntry>(r#""not an entry""#).is_err());
    }

    #[test]
    fn session_header_rejects_ids_that_are_not_a_file_name() {
        let ids = [
            "019a0000-0000-7000-8000-000000000000",
            "../../outside",
            "/abs/outside",
            "a\\b",
            "C:outside",
            "..",
            ".",
            "",
        ];
        let parsed: Vec<bool> = ids
            .iter()
            .map(|id| {
                let line = serde_json::json!({
                    "type": "session", "version": 3, "id": id,
                    "timestamp": "2026-01-01T00:00:00.000Z", "cwd": "/w"
                })
                .to_string();
                matches!(entry(&line), FileEntry::Header { .. })
            })
            .collect();
        assert_eq!(
            parsed,
            [true, false, false, false, false, false, false, false]
        );
    }
}
