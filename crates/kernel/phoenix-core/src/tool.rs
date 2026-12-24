use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessSandboxMode {
    #[default]
    Disabled,
    TrustedLocal,
    OsEnforced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    ReadOnly,
    Mutating,
    Destructive,
    External,
    Privileged,
}

impl RiskLevel {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RiskLevel::ReadOnly => "read_only",
            RiskLevel::Mutating => "mutating",
            RiskLevel::Destructive => "destructive",
            RiskLevel::External => "external",
            RiskLevel::Privileged => "privileged",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "read_only" => RiskLevel::ReadOnly,
            "mutating" => RiskLevel::Mutating,
            "destructive" => RiskLevel::Destructive,
            "external" => RiskLevel::External,
            "privileged" => RiskLevel::Privileged,
            _ => return None,
        })
    }

    #[must_use]
    pub fn requires_approval_by_default(self) -> bool {
        matches!(self, RiskLevel::Destructive | RiskLevel::Privileged)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolSource {
    Builtin,
    Mcp { server: String },
    Skill { skill: String },
    Python,
    Plugin { plugin: String },
}

/// A behavior a tool can perform, declared by the tool itself.
///
/// The set is open: a plugin may declare any capability it needs without a
/// kernel change, while the well-known capabilities use the constants here so
/// consumers agree on spelling. Policy code matches on capabilities, never on
/// tool names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ToolCapability(String);

impl ToolCapability {
    /// The tool searches the web.
    pub const WEB_SEARCH: &'static str = "web_search";
    /// The tool reads a web page.
    pub const WEB_READ: &'static str = "web_read";
    /// The tool runs a process.
    pub const PROCESS_EXECUTION: &'static str = "process_execution";
    /// The tool discovers other tools.
    pub const TOOL_SEARCH: &'static str = "tool_search";

    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    #[must_use]
    pub fn web_search() -> Self {
        Self::new(Self::WEB_SEARCH)
    }

    #[must_use]
    pub fn web_read() -> Self {
        Self::new(Self::WEB_READ)
    }

    #[must_use]
    pub fn process_execution() -> Self {
        Self::new(Self::PROCESS_EXECUTION)
    }

    #[must_use]
    pub fn tool_search() -> Self {
        Self::new(Self::TOOL_SEARCH)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ToolCapability {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub risk: RiskLevel,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    #[serde(default)]
    pub categories: Vec<String>,
    /// Capabilities this tool performs. Consumers match on these instead of
    /// the tool's name; an empty list means the tool declares none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<ToolCapability>,
    pub idempotent: bool,
    pub source: ToolSource,
}

impl ToolSpec {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
        risk: RiskLevel,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
            risk,
            timeout_ms: 60_000,
            max_output_bytes: 256 * 1024,
            categories: Vec::new(),
            capabilities: Vec::new(),
            idempotent: false,
            source: ToolSource::Builtin,
        }
    }

    #[must_use]
    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    #[must_use]
    pub fn with_max_output_bytes(mut self, bytes: usize) -> Self {
        self.max_output_bytes = bytes;
        self
    }

    #[must_use]
    pub fn with_categories(mut self, categories: &[&str]) -> Self {
        self.categories = categories.iter().map(ToString::to_string).collect();
        self
    }

    #[must_use]
    pub fn with_capabilities(mut self, capabilities: &[ToolCapability]) -> Self {
        self.capabilities = capabilities.to_vec();
        self
    }

    #[must_use]
    pub fn has_capability(&self, capability: &ToolCapability) -> bool {
        self.capabilities.contains(capability)
    }

    #[must_use]
    pub fn with_source(mut self, source: ToolSource) -> Self {
        self.source = source;
        self
    }

    #[must_use]
    pub fn with_idempotent(mut self, idempotent: bool) -> Self {
        self.idempotent = idempotent;
        self
    }

    #[must_use]
    pub fn to_function_definition(&self) -> Value {
        serde_json::json!({
            "name": self.name,
            "description": self.description,
            "parameters": self.input_schema,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolOutput {
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured: Option<Value>,
    pub is_error: bool,
    #[serde(default)]
    pub tool_failed: bool,
    pub truncated: bool,
    pub duration_ms: u64,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            structured: None,
            is_error: false,
            tool_failed: false,
            truncated: false,
            duration_ms: 0,
        }
    }

    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            structured: None,
            is_error: true,
            tool_failed: true,
            truncated: false,
            duration_ms: 0,
        }
    }

    #[must_use]
    pub fn into_result(mut self) -> Self {
        self.tool_failed = false;
        self
    }

    #[must_use]
    pub fn with_structured(mut self, value: Value) -> Self {
        self.structured = Some(value);
        self
    }

    #[must_use]
    pub fn with_duration(mut self, duration_ms: u64) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    #[must_use]
    pub fn truncate_to(mut self, max_bytes: usize) -> Self {
        let structured_bytes = self
            .structured
            .as_ref()
            .and_then(|value| serde_json::to_vec(value).ok())
            .map_or(0, |json| json.len());
        if structured_bytes > max_bytes {
            self.structured = None;
            self.truncated = true;
        }
        let content_budget = max_bytes.saturating_sub(if self.structured.is_some() {
            structured_bytes
        } else {
            0
        });
        if self.content.len() <= content_budget {
            return self;
        }
        let omitted = self.content.len().saturating_sub(content_budget);
        let marker = format!("\n\n[output truncated: {omitted} bytes omitted]\n\n");
        if marker.len() >= content_budget {
            let marker_end = (0..=content_budget)
                .rev()
                .find(|index| marker.is_char_boundary(*index))
                .unwrap_or(0);
            self.content = marker[..marker_end].to_string();
            self.truncated = true;
            return self;
        }

        let remaining = content_budget - marker.len();
        let head_budget = remaining.div_euclid(2);
        let tail_budget = remaining - head_budget;
        let mut head_end = head_budget;
        while head_end > 0 && !self.content.is_char_boundary(head_end) {
            head_end -= 1;
        }
        let mut tail_start = self.content.len().saturating_sub(tail_budget);
        while tail_start < self.content.len() && !self.content.is_char_boundary(tail_start) {
            tail_start += 1;
        }
        self.content = format!(
            "{}{}{}",
            &self.content[..head_end],
            marker,
            &self.content[tail_start..]
        );
        self.truncated = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum ToolDecision {
    Allow,
    Deny { reason: String },
    Ask { reason: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_respects_utf8_boundaries() {
        let out = ToolOutput::ok("é".repeat(100));
        let truncated = out.truncate_to(51);
        assert!(truncated.truncated);
        assert!(truncated.content.len() <= 51);
        assert!(truncated.content.starts_with("é"));
    }

    #[test]
    fn truncation_preserves_head_and_tail_diagnostics() {
        let content = format!("START {} END", "x".repeat(200));
        let truncated = ToolOutput::ok(content).truncate_to(80);
        assert!(truncated.truncated);
        assert!(truncated.content.len() <= 80);
        assert!(truncated.content.starts_with("START"));
        assert!(truncated.content.ends_with("END"));
        assert!(truncated.content.contains("output truncated:"));
    }

    #[test]
    fn structured_output_is_included_in_the_byte_budget() {
        let output = ToolOutput::ok("some text")
            .with_structured(serde_json::json!({"payload":"x".repeat(100)}))
            .truncate_to(32);
        assert!(output.truncated);
        assert!(output.structured.is_none());
        assert!(output.content.len() <= 32);

        let output = ToolOutput::ok("long text")
            .with_structured(serde_json::json!({"ok":true}))
            .truncate_to(16);
        assert!(output.truncated);
        let structured_size = serde_json::to_vec(output.structured.as_ref().unwrap())
            .unwrap()
            .len();
        assert!(output.content.len() + structured_size <= 16);
    }

    #[test]
    fn short_output_is_not_marked_truncated() {
        let out = ToolOutput::ok("short").truncate_to(1024);
        assert!(!out.truncated);
    }

    #[test]
    fn destructive_risk_requires_approval_by_default() {
        assert!(RiskLevel::Destructive.requires_approval_by_default());
        assert!(!RiskLevel::ReadOnly.requires_approval_by_default());
    }

    #[test]
    fn function_definition_shape_is_stable() {
        let spec = ToolSpec::new(
            "fs_read",
            "read a file",
            serde_json::json!({"type": "object"}),
            RiskLevel::ReadOnly,
        );
        let def = spec.to_function_definition();
        assert_eq!(def["name"], "fs_read");
        assert_eq!(def["parameters"]["type"], "object");
    }

    #[test]
    fn a_new_tool_spec_declares_no_capabilities() {
        let spec = ToolSpec::new("t", "d", serde_json::json!({}), RiskLevel::ReadOnly);
        assert_eq!(spec.capabilities.len(), 0);
        assert!(!spec.has_capability(&ToolCapability::web_search()));
    }

    #[test]
    fn declared_tool_capabilities_round_trip_through_serde() {
        let spec = ToolSpec::new("t", "d", serde_json::json!({}), RiskLevel::ReadOnly)
            .with_capabilities(&[ToolCapability::web_search(), ToolCapability::new("custom")]);
        assert!(spec.has_capability(&ToolCapability::web_search()));
        assert!(spec.has_capability(&ToolCapability::new("custom")));
        let encoded = serde_json::to_string(&spec).unwrap();
        let decoded: ToolSpec = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, spec);
    }

    #[test]
    fn a_tool_spec_written_before_capabilities_existed_still_deserializes() {
        let legacy = serde_json::json!({
            "name": "t",
            "description": "d",
            "input_schema": {},
            "risk": "read_only",
            "timeout_ms": 1000,
            "max_output_bytes": 10,
            "idempotent": false,
            "source": {"type": "builtin"}
        });
        let decoded: ToolSpec = serde_json::from_value(legacy).unwrap();
        assert_eq!(decoded.capabilities.len(), 0);
    }
}
