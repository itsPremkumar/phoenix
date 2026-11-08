//! Session format generations and adjacent migrations.
//!
//! A stored session declares the format generation it was written in. Reading a
//! supported older generation translates it in memory; writing publishes a new
//! generation beside the untouched source. A committed generation is never
//! rewritten, because a reader must always be able to open what was written.
//!
//! The migration chain is explicit: one step per hop, each step a named function.
//! A future generation is refused rather than guessed at.

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// The generation this build writes.
pub const CURRENT_FORMAT_VERSION: u32 = 2;
/// The service name.
pub const SESSION_FORMAT_SERVICE: &str = "session.format";

fn current_version() -> u32 {
    CURRENT_FORMAT_VERSION
}

/// The session header, present in every generation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHeader {
    /// Stable session identity.
    pub session_id: String,
    /// Optional display title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Creation time in Unix epoch milliseconds.
    #[serde(default)]
    pub created_at_ms: u64,
}

/// Why a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEndReason {
    /// The turn finished its work.
    Completed,
    /// A caller cancelled the turn.
    Cancelled,
    /// A step failed and the turn stopped.
    Failed,
}

/// One todo entry inside a todo/write record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoRecord {
    /// Short imperative line.
    pub content: String,
    /// pending, in_progress, or completed.
    pub status: String,
}

/// One file inside a deliverables/presented record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentedFileRecord {
    /// Path as declared.
    pub path: String,
    /// Optional description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One durable record in the session log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionRecord {
    /// A turn opened.
    TurnStart {
        /// Turn number, 1-based within the session.
        turn: u64,
    },
    /// An accepted user message.
    UserMessage {
        /// Message text.
        text: String,
    },
    /// A committed assistant message.
    AssistantMessage {
        /// Message text.
        text: String,
        /// Route that produced it, when known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// A tool invocation the model issued.
    ToolCall {
        /// Model-issued call id.
        call_id: String,
        /// Tool name.
        tool: String,
        /// Arguments as submitted.
        #[serde(default)]
        arguments: Value,
    },
    /// The settled result of a tool call.
    ToolResult {
        /// Call id this answers.
        call_id: String,
        /// Tool name.
        tool: String,
        /// Model-facing text.
        output: String,
        /// Whether the call failed.
        #[serde(default)]
        is_error: bool,
    },
    /// A whole-list todo snapshot (generation 2).
    TodoWrite {
        /// The complete replacement list.
        #[serde(default)]
        todos: Vec<TodoRecord>,
    },
    /// The files a turn handed to the user (generation 2).
    DeliverablePresented {
        /// Declared files.
        #[serde(default)]
        files: Vec<PresentedFileRecord>,
    },
    /// A turn closed.
    TurnEnd {
        /// Turn number.
        turn: u64,
        /// Why it ended.
        reason: TurnEndReason,
    },
}

/// A complete session document in the current logical generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionDocument {
    /// Generation of the parsed document.
    #[serde(default = "current_version")]
    pub format_version: u32,
    /// Session header.
    pub header: SessionHeader,
    /// Durable records in order.
    #[serde(default)]
    pub records: Vec<SessionRecord>,
}

/// Generation 0: a flat message list and no turn envelope.
#[derive(Debug, Clone, Deserialize)]
struct LegacyDocumentV0 {
    #[serde(default)]
    header: SessionHeader,
    #[serde(default)]
    messages: Vec<LegacyMessage>,
}

#[derive(Debug, Clone, Deserialize)]
struct LegacyMessage {
    role: String,
    #[serde(default)]
    text: String,
}

/// Why a document could not be read or written.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// The document is not valid JSON or does not match its generation.
    #[error("malformed session document: {0}")]
    Malformed(String),
    /// The document was written by a newer build.
    #[error("session format generation {found} is newer than this build supports ({supported}); open it with a newer build")]
    FutureVersion {
        /// The generation found.
        found: u32,
        /// The generation this build supports.
        supported: u32,
    },
    /// A write was asked to produce an older generation.
    #[error("refusing to write generation {0}: a committed generation is never rewritten")]
    RefuseDowngrade(u32),
}

/// One applied migration step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationStep {
    /// Generation before the step.
    pub from: u32,
    /// Generation after the step.
    pub to: u32,
}

impl MigrationStep {
    /// A stable label such as v0->v1.
    pub fn label(&self) -> String {
        format!("v{}->v{}", self.from, self.to)
    }
}

/// A decoded document plus the migrations that produced it.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedSession {
    /// The document in the current logical generation.
    pub document: SessionDocument,
    /// The migrations applied, in order. Empty when the source was current.
    pub migrations: Vec<MigrationStep>,
}

/// Decode one JSON document, migrating it to the current generation.
pub fn decode(document: &str) -> Result<DecodedSession, FormatError> {
    let value: Value = serde_json::from_str(document)
        .map_err(|error| FormatError::Malformed(error.to_string()))?;
    let version = value
        .get("format_version")
        .and_then(Value::as_u64)
        .map(|number| number as u32)
        .unwrap_or(0);
    if version > CURRENT_FORMAT_VERSION {
        return Err(FormatError::FutureVersion {
            found: version,
            supported: CURRENT_FORMAT_VERSION,
        });
    }
    let mut migrations = Vec::new();
    let mut current = value;
    let mut from = version;
    while from < CURRENT_FORMAT_VERSION {
        current = migrate(from, current)?;
        migrations.push(MigrationStep { from, to: from + 1 });
        from += 1;
    }
    let mut document: SessionDocument = serde_json::from_value(current)
        .map_err(|error| FormatError::Malformed(error.to_string()))?;
    document.format_version = CURRENT_FORMAT_VERSION;
    Ok(DecodedSession {
        document,
        migrations,
    })
}

/// Encode one document for writing. Only the current generation may be written.
pub fn encode(document: &SessionDocument) -> Result<String, FormatError> {
    if document.format_version != CURRENT_FORMAT_VERSION {
        return Err(FormatError::RefuseDowngrade(document.format_version));
    }
    serde_json::to_string_pretty(document)
        .map_err(|error| FormatError::Malformed(error.to_string()))
}

/// The file name a generation is stored under.
///
/// Generation 0 used the unversioned name; every later generation names itself.
pub fn generation_path(version: u32) -> String {
    match version {
        0 => "session.jsonl".to_string(),
        other => format!("session.v{other}.jsonl"),
    }
}

/// The generation a stored file name declares, when it declares one.
pub fn parse_generation(file_name: &str) -> Option<u32> {
    if file_name == "session.jsonl" {
        return Some(0);
    }
    let rest = file_name.strip_prefix("session.v")?;
    let digits = rest.strip_suffix(".jsonl")?;
    digits.parse().ok()
}

fn migrate(from: u32, value: Value) -> Result<Value, FormatError> {
    match from {
        0 => migrate_v0_to_v1(value),
        1 => migrate_v1_to_v2(value),
        other => Err(FormatError::FutureVersion {
            found: other,
            supported: CURRENT_FORMAT_VERSION,
        }),
    }
}

/// v0 -> v1: wrap the flat message list in a turn envelope.
fn migrate_v0_to_v1(value: Value) -> Result<Value, FormatError> {
    let legacy: LegacyDocumentV0 = serde_json::from_value(value)
        .map_err(|error| FormatError::Malformed(format!("generation 0: {error}")))?;
    let mut records = Vec::with_capacity(legacy.messages.len());
    let mut turn = 0u64;
    for message in legacy.messages {
        match message.role.as_str() {
            "user" => {
                turn += 1;
                records.push(SessionRecord::TurnStart { turn });
                records.push(SessionRecord::UserMessage { text: message.text });
            }
            "assistant" => {
                if turn == 0 {
                    turn = 1;
                    records.push(SessionRecord::TurnStart { turn });
                }
                records.push(SessionRecord::AssistantMessage {
                    text: message.text,
                    model: None,
                });
            }
            other => {
                return Err(FormatError::Malformed(format!(
                    "generation 0: unknown message role {other}"
                )))
            }
        }
    }
    if turn > 0 {
        records.push(SessionRecord::TurnEnd {
            turn,
            reason: TurnEndReason::Completed,
        });
    }
    serde_json::to_value(SessionDocument {
        format_version: 1,
        header: legacy.header,
        records,
    })
    .map_err(|error| FormatError::Malformed(error.to_string()))
}

/// v1 -> v2: the todo and deliverable records were added; nothing to rewrite.
fn migrate_v1_to_v2(mut value: Value) -> Result<Value, FormatError> {
    let object = value
        .as_object_mut()
        .ok_or_else(|| FormatError::Malformed("generation 1: expected an object".into()))?;
    object.insert("format_version".into(), Value::from(2));
    Ok(value)
}

/// The codec service.
#[derive(Debug, Default, Clone, Copy)]
pub struct SessionFormat;

impl SessionFormat {
    /// Decode a stored document.
    pub fn decode(document: &str) -> Result<DecodedSession, FormatError> {
        decode(document)
    }

    /// Encode a document for writing.
    pub fn encode(document: &SessionDocument) -> Result<String, FormatError> {
        encode(document)
    }
}

/// The plugin (phoenix.session.format).
pub struct SessionFormatPlugin {
    manifest: PluginManifest,
}

impl SessionFormatPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.session.format";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("memory", "session_format"));
        manifest.capabilities.extend([
            "session.format.versioned".to_string(),
            "session.format.migrations".to_string(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest }
    }
}

impl Default for SessionFormatPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for SessionFormatPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(SESSION_FORMAT_SERVICE, std::sync::Arc::new(SessionFormat))
            .map_err(|error| error.to_string())?;
        tracing::info!(
            plugin = Self::ID,
            generation = CURRENT_FORMAT_VERSION,
            "session format mounted"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_zero_is_wrapped_into_turns() {
        let legacy = serde_json::json!({
            "format_version": 0,
            "header": {"session_id": "s1"},
            "messages": [
                {"role": "user", "text": "hello"},
                {"role": "assistant", "text": "hi"}
            ]
        })
        .to_string();
        let decoded = decode(&legacy).unwrap();
        assert_eq!(decoded.document.format_version, CURRENT_FORMAT_VERSION);
        assert_eq!(
            decoded.migrations,
            vec![
                MigrationStep { from: 0, to: 1 },
                MigrationStep { from: 1, to: 2 }
            ]
        );
        assert_eq!(decoded.document.records.len(), 4);
        assert!(matches!(
            decoded.document.records[0],
            SessionRecord::TurnStart { turn: 1 }
        ));
        assert!(matches!(
            decoded.document.records[1],
            SessionRecord::UserMessage { .. }
        ));
    }

    #[test]
    fn a_current_document_round_trips_without_migration() {
        let document = SessionDocument {
            format_version: CURRENT_FORMAT_VERSION,
            header: SessionHeader {
                session_id: "s1".into(),
                title: Some("demo".into()),
                created_at_ms: 7,
            },
            records: vec![SessionRecord::TodoWrite {
                todos: vec![TodoRecord {
                    content: "ship".into(),
                    status: "pending".into(),
                }],
            }],
        };
        let encoded = encode(&document).unwrap();
        let decoded = decode(&encoded).unwrap();
        assert!(decoded.migrations.is_empty());
        assert_eq!(decoded.document, document);
    }

    #[test]
    fn a_future_generation_is_refused() {
        let future =
            serde_json::json!({"format_version": 9, "header": {"session_id": "x"}}).to_string();
        assert!(matches!(
            decode(&future),
            Err(FormatError::FutureVersion { found: 9, .. })
        ));
    }

    #[test]
    fn writing_an_older_generation_is_refused() {
        let document = SessionDocument {
            format_version: 1,
            header: SessionHeader::default(),
            records: Vec::new(),
        };
        assert!(matches!(
            encode(&document),
            Err(FormatError::RefuseDowngrade(1))
        ));
    }

    #[test]
    fn generation_file_names_are_stable() {
        assert_eq!(generation_path(0), "session.jsonl");
        assert_eq!(generation_path(2), "session.v2.jsonl");
        assert_eq!(parse_generation("session.jsonl"), Some(0));
        assert_eq!(parse_generation("session.v3.jsonl"), Some(3));
        assert_eq!(parse_generation("session.v3.jsonl.zst"), None);
        assert_eq!(parse_generation("notes.txt"), None);
    }

    #[test]
    fn an_unknown_role_in_generation_zero_fails_loudly() {
        let legacy = serde_json::json!({
            "format_version": 0,
            "header": {"session_id": "s1"},
            "messages": [{"role": "system", "text": "x"}]
        })
        .to_string();
        assert!(matches!(decode(&legacy), Err(FormatError::Malformed(_))));
    }

    #[test]
    fn malformed_json_is_reported_not_panicked() {
        assert!(matches!(
            decode("{not json"),
            Err(FormatError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn the_plugin_registers_the_codec() {
        let plugin = SessionFormatPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(SessionFormatPlugin::ID, grants);
        plugin.activate(context).await.unwrap();
    }
}
