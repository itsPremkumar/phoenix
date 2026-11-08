//! Session query.
//!
//! A session log is only durable history if it can be read back. This crate
//! indexes committed records and answers three questions:
//!
//! * search - which records match this filter, paged;
//! * trace - what call and result pair belongs to this tool call id;
//! * export - give me the matching records as JSON Lines.
//!
//! The index is append-oriented: a record whose sequence does not advance is
//! refused, so a consumer cannot silently read a reordered history.

use std::collections::BTreeMap;
use std::sync::Mutex;

use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use phoenix_session_format::SessionRecord;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

/// The service name.
pub const SESSION_INDEX_SERVICE: &str = "session.index";
/// The search tool name.
pub const SEARCH_TOOL: &str = "session_search";
/// The trace tool name.
pub const TRACE_TOOL: &str = "session_trace";
/// The default page size.
pub const DEFAULT_LIMIT: usize = 50;
/// The largest page a caller may request.
pub const MAX_LIMIT: usize = 200;

/// One indexed record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexedRecord {
    /// Committed sequence number.
    pub seq: u64,
    /// Owning session.
    pub session_id: String,
    /// Unix epoch milliseconds.
    pub timestamp_ms: u64,
    /// The durable record.
    pub record: SessionRecord,
}

/// The record family a filter can select.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    /// A turn opened.
    TurnStart,
    /// A user message.
    UserMessage,
    /// An assistant message.
    AssistantMessage,
    /// A tool call.
    ToolCall,
    /// A tool result.
    ToolResult,
    /// A todo snapshot.
    Todo,
    /// A deliverable declaration.
    Deliverable,
    /// A turn closed.
    TurnEnd,
}

impl RecordKind {
    /// The family of one record.
    pub fn of(record: &SessionRecord) -> Self {
        match record {
            SessionRecord::TurnStart { .. } => Self::TurnStart,
            SessionRecord::UserMessage { .. } => Self::UserMessage,
            SessionRecord::AssistantMessage { .. } => Self::AssistantMessage,
            SessionRecord::ToolCall { .. } => Self::ToolCall,
            SessionRecord::ToolResult { .. } => Self::ToolResult,
            SessionRecord::TodoWrite { .. } => Self::Todo,
            SessionRecord::DeliverablePresented { .. } => Self::Deliverable,
            SessionRecord::TurnEnd { .. } => Self::TurnEnd,
        }
    }

    /// A stable label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TurnStart => "turn_start",
            Self::UserMessage => "user_message",
            Self::AssistantMessage => "assistant_message",
            Self::ToolCall => "tool_call",
            Self::ToolResult => "tool_result",
            Self::Todo => "todo",
            Self::Deliverable => "deliverable",
            Self::TurnEnd => "turn_end",
        }
    }

    /// Parse a label supplied by a caller.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "turn_start" => Self::TurnStart,
            "user_message" => Self::UserMessage,
            "assistant_message" => Self::AssistantMessage,
            "tool_call" => Self::ToolCall,
            "tool_result" => Self::ToolResult,
            "todo" => Self::Todo,
            "deliverable" => Self::Deliverable,
            "turn_end" => Self::TurnEnd,
            _ => return None,
        })
    }
}

/// One query.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueryFilter {
    /// Restrict to one session.
    pub session_id: Option<String>,
    /// Restrict to these families. Empty means every family.
    pub kinds: Vec<RecordKind>,
    /// Case-insensitive substring over the record text.
    pub text: Option<String>,
    /// Restrict to one tool name.
    pub tool: Option<String>,
    /// Inclusive lower bound in epoch milliseconds.
    pub from_ms: Option<u64>,
    /// Inclusive upper bound in epoch milliseconds.
    pub to_ms: Option<u64>,
    /// Page size, clamped to 1..=200.
    pub limit: usize,
    /// Page offset.
    pub offset: usize,
}

impl QueryFilter {
    fn effective_limit(&self) -> usize {
        if self.limit == 0 {
            DEFAULT_LIMIT
        } else {
            self.limit.min(MAX_LIMIT)
        }
    }
}

/// One page of results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryPage {
    /// Matching records before paging.
    pub total: usize,
    /// The requested page.
    pub records: Vec<IndexedRecord>,
    /// True when more records exist after this page.
    pub has_more: bool,
}

/// Counts per family.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryStats {
    /// Records per family.
    pub by_kind: BTreeMap<String, usize>,
    /// Total records.
    pub total: usize,
    /// Distinct sessions.
    pub sessions: usize,
}

/// Why an index operation failed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QueryError {
    /// A record did not advance the sequence.
    #[error("session index expected sequence greater than {last}, received {actual}")]
    OutOfOrder {
        /// Last accepted sequence.
        last: u64,
        /// Sequence supplied.
        actual: u64,
    },
    /// A filter named an unknown family.
    #[error("unknown record kind {0}")]
    UnknownKind(String),
}

/// The append-only index.
#[derive(Debug, Default)]
pub struct SessionIndex {
    records: Mutex<Vec<IndexedRecord>>,
}

impl SessionIndex {
    /// Build an empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one record.
    pub fn insert(&self, record: IndexedRecord) -> Result<(), QueryError> {
        let mut records = self
            .records
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(last) = records.last() {
            if record.seq <= last.seq {
                return Err(QueryError::OutOfOrder {
                    last: last.seq,
                    actual: record.seq,
                });
            }
        }
        records.push(record);
        Ok(())
    }

    /// Search with a filter.
    pub fn search(&self, filter: &QueryFilter) -> QueryPage {
        let records = self
            .records
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let matched: Vec<&IndexedRecord> = records
            .iter()
            .filter(|record| matches(record, filter))
            .collect();
        let total = matched.len();
        let limit = filter.effective_limit();
        let page = matched
            .into_iter()
            .skip(filter.offset)
            .take(limit)
            .cloned()
            .collect::<Vec<_>>();
        QueryPage {
            total,
            has_more: filter.offset + page.len() < total,
            records: page,
        }
    }

    /// The call and result pair for one tool call id.
    pub fn trace(&self, session_id: &str, call_id: &str) -> Vec<IndexedRecord> {
        let records = self
            .records
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        records
            .iter()
            .filter(|record| record.session_id == session_id)
            .filter(|record| match &record.record {
                SessionRecord::ToolCall { call_id: id, .. }
                | SessionRecord::ToolResult { call_id: id, .. } => id == call_id,
                _ => false,
            })
            .cloned()
            .collect()
    }

    /// Matching records as JSON Lines.
    pub fn export_jsonl(&self, filter: &QueryFilter) -> Result<String, QueryError> {
        let page = self.search(&QueryFilter {
            offset: 0,
            limit: MAX_LIMIT,
            ..filter.clone()
        });
        let mut out = String::new();
        for record in page.records {
            let line = serde_json::to_string(&record)
                .map_err(|error| QueryError::UnknownKind(error.to_string()))?;
            out.push_str(&line);
            out.push('\n');
        }
        Ok(out)
    }

    /// Counts per family.
    pub fn stats(&self) -> QueryStats {
        let records = self
            .records
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
        let mut sessions = std::collections::BTreeSet::new();
        for record in records.iter() {
            *by_kind
                .entry(RecordKind::of(&record.record).as_str().to_string())
                .or_default() += 1;
            sessions.insert(record.session_id.clone());
        }
        QueryStats {
            by_kind,
            total: records.len(),
            sessions: sessions.len(),
        }
    }
}

fn matches(record: &IndexedRecord, filter: &QueryFilter) -> bool {
    if let Some(session_id) = &filter.session_id {
        if &record.session_id != session_id {
            return false;
        }
    }
    if !filter.kinds.is_empty() && !filter.kinds.contains(&RecordKind::of(&record.record)) {
        return false;
    }
    if let Some(from) = filter.from_ms {
        if record.timestamp_ms < from {
            return false;
        }
    }
    if let Some(to) = filter.to_ms {
        if record.timestamp_ms > to {
            return false;
        }
    }
    if let Some(tool) = &filter.tool {
        let name = match &record.record {
            SessionRecord::ToolCall { tool, .. } | SessionRecord::ToolResult { tool, .. } => {
                Some(tool)
            }
            _ => None,
        };
        if name != Some(tool) {
            return false;
        }
    }
    if let Some(text) = &filter.text {
        let needle = text.to_lowercase();
        if !haystack(&record.record).to_lowercase().contains(&needle) {
            return false;
        }
    }
    true
}

fn haystack(record: &SessionRecord) -> String {
    match record {
        SessionRecord::UserMessage { text } | SessionRecord::AssistantMessage { text, .. } => {
            text.clone()
        }
        SessionRecord::ToolCall {
            tool, arguments, ..
        } => format!("{tool} {arguments}"),
        SessionRecord::ToolResult { tool, output, .. } => format!("{tool} {output}"),
        SessionRecord::TodoWrite { todos } => todos
            .iter()
            .map(|todo| format!("{} {}", todo.content, todo.status))
            .collect::<Vec<_>>()
            .join(" "),
        SessionRecord::DeliverablePresented { files } => files
            .iter()
            .map(|file| file.path.clone())
            .collect::<Vec<_>>()
            .join(" "),
        SessionRecord::TurnStart { .. } | SessionRecord::TurnEnd { .. } => String::new(),
    }
}

fn filter_from_arguments(arguments: &Value) -> Result<QueryFilter, QueryError> {
    let mut filter = QueryFilter {
        session_id: arguments
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::to_string),
        text: arguments
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string),
        tool: arguments
            .get("tool")
            .and_then(Value::as_str)
            .map(str::to_string),
        limit: arguments
            .get("limit")
            .and_then(Value::as_u64)
            .map(|value| value as usize)
            .unwrap_or(DEFAULT_LIMIT),
        offset: arguments
            .get("offset")
            .and_then(Value::as_u64)
            .map(|value| value as usize)
            .unwrap_or(0),
        ..QueryFilter::default()
    };
    if let Some(kinds) = arguments.get("kinds").and_then(Value::as_array) {
        for kind in kinds {
            let label = kind.as_str().unwrap_or_default();
            filter.kinds.push(
                RecordKind::parse(label).ok_or_else(|| QueryError::UnknownKind(label.into()))?,
            );
        }
    }
    Ok(filter)
}

/// The search tool.
pub struct SessionSearchTool {
    index: std::sync::Arc<SessionIndex>,
}

impl SessionSearchTool {
    /// Build the tool over the shared index.
    pub fn new(index: std::sync::Arc<SessionIndex>) -> Self {
        Self { index }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            SEARCH_TOOL,
            "Search this session's durable records by session, record family, tool name or text. Returns matching records with their sequence numbers and timestamps.",
            json!({
                "type": "object",
                "properties": {
                    "session_id": {"type": "string"},
                    "kinds": {
                        "type": "array",
                        "items": {
                            "type": "string",
                            "enum": ["turn_start", "user_message", "assistant_message", "tool_call", "tool_result", "todo", "deliverable", "turn_end"]
                        }
                    },
                    "text": {"type": "string"},
                    "tool": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": MAX_LIMIT},
                    "offset": {"type": "integer", "minimum": 0}
                },
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(15_000)
        .with_categories(&["session", "search"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: SessionQueryPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for SessionSearchTool {
    fn plugin_id(&self) -> &str {
        SessionQueryPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let filter = match filter_from_arguments(arguments) {
            Ok(filter) => filter,
            Err(error) => return ToolOutput::error(error.to_string()),
        };
        let page = self.index.search(&filter);
        let mut content = format!("{} matching record(s)", page.total);
        for record in &page.records {
            content.push_str(&format!(
                "\n- #{} {}",
                record.seq,
                RecordKind::of(&record.record).as_str()
            ));
        }
        ToolOutput::ok(content).with_structured(
            serde_json::to_value(&page).unwrap_or_else(|_| json!({"total": page.total})),
        )
    }
}

/// The trace tool.
pub struct SessionTraceTool {
    index: std::sync::Arc<SessionIndex>,
}

impl SessionTraceTool {
    /// Build the tool over the shared index.
    pub fn new(index: std::sync::Arc<SessionIndex>) -> Self {
        Self { index }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            TRACE_TOOL,
            "Read the tool call and its result for one call id in a session.",
            json!({
                "type": "object",
                "properties": {
                    "session_id": {"type": "string"},
                    "call_id": {"type": "string"}
                },
                "required": ["session_id", "call_id"],
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(15_000)
        .with_categories(&["session", "trace"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: SessionQueryPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for SessionTraceTool {
    fn plugin_id(&self) -> &str {
        SessionQueryPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let session_id = arguments
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let call_id = arguments
            .get("call_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if session_id.is_empty() || call_id.is_empty() {
            return ToolOutput::error("session_id and call_id are required");
        }
        let records = self.index.trace(session_id, call_id);
        if records.is_empty() {
            return ToolOutput::error(format!("no records for call {call_id} in {session_id}"));
        }
        let mut content = format!("{} record(s) for call {call_id}", records.len());
        for record in &records {
            content.push_str(&format!("\n- {}", RecordKind::of(&record.record).as_str()));
        }
        ToolOutput::ok(content)
            .with_structured(serde_json::to_value(&records).unwrap_or(Value::Null))
    }
}

/// The plugin (phoenix.session.query).
pub struct SessionQueryPlugin {
    manifest: PluginManifest,
    index: std::sync::Arc<SessionIndex>,
}

impl SessionQueryPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.session.query";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("memory", "session_query"));
        manifest.capabilities.extend([
            "session.query.search".to_string(),
            "session.query.trace".to_string(),
            "session.query.export".to_string(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            index: std::sync::Arc::new(SessionIndex::new()),
        }
    }

    /// The shared index.
    pub fn index(&self) -> std::sync::Arc<SessionIndex> {
        self.index.clone()
    }
}

impl Default for SessionQueryPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for SessionQueryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(SESSION_INDEX_SERVICE, self.index.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(SessionSearchTool::new(
                self.index.clone(),
            )))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(SessionTraceTool::new(
                self.index.clone(),
            )))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(seq: u64, timestamp_ms: u64, record: SessionRecord) -> IndexedRecord {
        IndexedRecord {
            seq,
            session_id: "s1".into(),
            timestamp_ms,
            record,
        }
    }

    fn index() -> SessionIndex {
        let index = SessionIndex::new();
        index
            .insert(record(1, 100, SessionRecord::TurnStart { turn: 1 }))
            .unwrap();
        index
            .insert(record(
                2,
                110,
                SessionRecord::ToolCall {
                    call_id: "c1".into(),
                    tool: "read".into(),
                    arguments: json!({"path": "a.txt"}),
                },
            ))
            .unwrap();
        index
            .insert(record(
                3,
                120,
                SessionRecord::ToolResult {
                    call_id: "c1".into(),
                    tool: "read".into(),
                    output: "file contents".into(),
                    is_error: false,
                },
            ))
            .unwrap();
        index
            .insert(record(
                4,
                130,
                SessionRecord::AssistantMessage {
                    text: "The file says hello".into(),
                    model: None,
                },
            ))
            .unwrap();
        index
    }

    #[test]
    fn text_search_is_case_insensitive() {
        let index = index();
        let page = index.search(&QueryFilter {
            text: Some("HELLO".into()),
            ..QueryFilter::default()
        });
        assert_eq!(page.total, 1);
        assert!(matches!(
            page.records[0].record,
            SessionRecord::AssistantMessage { .. }
        ));
    }

    #[test]
    fn kind_and_tool_filters_narrow_the_page() {
        let index = index();
        let page = index.search(&QueryFilter {
            kinds: vec![RecordKind::ToolCall, RecordKind::ToolResult],
            tool: Some("read".into()),
            limit: 1,
            ..QueryFilter::default()
        });
        assert_eq!(page.total, 2);
        assert_eq!(page.records.len(), 1);
        assert!(page.has_more);
    }

    #[test]
    fn time_bounds_exclude_older_records() {
        let index = index();
        let page = index.search(&QueryFilter {
            from_ms: Some(115),
            ..QueryFilter::default()
        });
        assert_eq!(page.total, 2);
    }

    #[test]
    fn a_trace_returns_the_call_and_its_result() {
        let index = index();
        let trace = index.trace("s1", "c1");
        assert_eq!(trace.len(), 2);
        assert_eq!(trace[0].seq, 2);
        assert_eq!(trace[1].seq, 3);
        assert!(index.trace("other", "c1").is_empty());
    }

    #[test]
    fn export_writes_one_json_line_per_record() {
        let index = index();
        let exported = index.export_jsonl(&QueryFilter::default()).unwrap();
        assert_eq!(exported.lines().count(), 4);
        assert!(exported.lines().all(|line| line.starts_with('{')));
    }

    #[test]
    fn the_index_refuses_a_non_advancing_sequence() {
        let index = index();
        let error = index
            .insert(record(
                3,
                999,
                SessionRecord::TurnEnd {
                    turn: 1,
                    reason: phoenix_session_format::TurnEndReason::Completed,
                },
            ))
            .unwrap_err();
        assert!(matches!(
            error,
            QueryError::OutOfOrder { last: 4, actual: 3 }
        ));
    }

    #[test]
    fn stats_count_each_family() {
        let index = index();
        let stats = index.stats();
        assert_eq!(stats.total, 4);
        assert_eq!(stats.sessions, 1);
        assert_eq!(stats.by_kind.get("tool_call"), Some(&1));
    }

    #[tokio::test]
    async fn the_search_tool_pages_results() {
        let index = std::sync::Arc::new(index());
        let tool = SessionSearchTool::new(index);
        let output = tool
            .execute(&json!({"kinds": ["tool_call", "tool_result"], "limit": 1}))
            .await;
        assert!(!output.is_error, "{}", output.content);
        let page = output.structured.unwrap();
        assert_eq!(page["total"], 2);
        assert_eq!(page["records"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_trace_tool_reports_a_missing_call() {
        let index = std::sync::Arc::new(index());
        let tool = SessionTraceTool::new(index);
        let output = tool
            .execute(&json!({"session_id": "s1", "call_id": "missing"}))
            .await;
        assert!(output.is_error);
    }

    #[tokio::test]
    async fn an_unknown_kind_is_refused_by_the_tool() {
        let index = std::sync::Arc::new(index());
        let tool = SessionSearchTool::new(index);
        let output = tool.execute(&json!({"kinds": ["nonsense"]})).await;
        assert!(output.is_error);
    }

    #[tokio::test]
    async fn the_plugin_registers_both_tools() {
        let plugin = SessionQueryPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test(SessionQueryPlugin::ID, grants);
        plugin.activate(context.clone()).await.unwrap();
        let names = context.tool_names();
        assert!(names.contains(&SEARCH_TOOL.to_string()));
        assert!(names.contains(&TRACE_TOOL.to_string()));
    }
}
