//! Tool contracts.
//!
//! A tool is a typed function with a declared JSON Schema, a risk classification, and hard
//! execution limits. Discovery (`ToolSpec`) is separate from authorization (see
//! `phoenix-security`) and from execution (see `phoenix-tools`), because a model may *see* a
//! tool it is not permitted to *run*.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Operator-selected execution trust boundary for local processes. `OsEnforced` is a request,
/// not a claim; the runtime must reject it unless a verified platform backend is available.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessSandboxMode {
    #[default]
    Disabled,
    TrustedLocal,
    OsEnforced,
}

/// How dangerous a tool is. Drives approval policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    /// Reads local state only. No side effects.
    ReadOnly,
    /// Writes inside the workspace, or performs a reversible local mutation.
    Mutating,
    /// Irreversible local mutation, destructive shell, or credential-adjacent access.
    Destructive,
    /// Network egress or third-party side effects.
    External,
    /// Administrative control of the runtime or unsandboxed process-level host access.
    Privileged,
}

impl RiskLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            RiskLevel::ReadOnly => "read_only",
            RiskLevel::Mutating => "mutating",
            RiskLevel::Destructive => "destructive",
            RiskLevel::External => "external",
            RiskLevel::Privileged => "privileged",
        }
    }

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

    /// Whether the risk class requires a human approval by default.
    pub fn requires_approval_by_default(&self) -> bool {
        matches!(self, RiskLevel::Destructive | RiskLevel::Privileged)
    }
}

/// Where a tool implementation came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolSource {
    Builtin,
    Mcp { server: String },
    Skill { skill: String },
    Python,
    Plugin { plugin: String },
}

/// Discovery record for a tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// Namespaced name, e.g. `fs_read` or `mcp__github__list_issues`.
    pub name: String,
    pub description: String,
    /// JSON Schema (draft 2020-12 subset) for the arguments object.
    pub input_schema: Value,
    pub risk: RiskLevel,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    #[serde(default)]
    pub categories: Vec<String>,
    /// Whether the tool can be safely retried without duplicating side effects.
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
            idempotent: false,
            source: ToolSource::Builtin,
        }
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    pub fn with_max_output_bytes(mut self, bytes: usize) -> Self {
        self.max_output_bytes = bytes;
        self
    }

    pub fn with_categories(mut self, categories: &[&str]) -> Self {
        self.categories = categories.iter().map(|c| c.to_string()).collect();
        self
    }

    pub fn with_source(mut self, source: ToolSource) -> Self {
        self.source = source;
        self
    }

    pub fn with_idempotent(mut self, idempotent: bool) -> Self {
        self.idempotent = idempotent;
        self
    }

    /// The provider-facing function definition (OpenAI/Anthropic compatible shape).
    pub fn to_function_definition(&self) -> Value {
        serde_json::json!({
            "name": self.name,
            "description": self.description,
            "parameters": self.input_schema,
        })
    }
}

/// Result of one tool invocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolOutput {
    /// Text shown to the model.
    pub content: String,
    /// Machine-readable result for programmatic callers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured: Option<Value>,
    pub is_error: bool,
    /// Whether the tool itself failed, as opposed to the work it did.
    ///
    /// A command that ran and reported a failure — a test that does not pass, a
    /// compiler that found an error — is a result the model has to see in order to fix
    /// it, not a broken tool. Only a tool that could not do its job is a tool failure,
    /// and only tool failures end a run that is going nowhere.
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

    /// Mark the output as a result the model should act on rather than a broken tool.
    ///
    /// The output is still an error — the work failed — but the tool did its job and
    /// reported what happened.
    pub fn as_result(mut self) -> Self {
        self.tool_failed = false;
        self
    }

    pub fn with_structured(mut self, value: Value) -> Self {
        self.structured = Some(value);
        self
    }

    pub fn with_duration(mut self, duration_ms: u64) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    /// Truncate to a byte budget on UTF-8 boundaries, keeping both the beginning and
    /// the end visible so diagnostics near the end are less likely to disappear.
    pub fn truncate_to(mut self, max_bytes: usize) -> Self {
        let structured_bytes = self
            .structured
            .as_ref()
            .and_then(|value| serde_json::to_vec(value).ok())
            .map_or(0, |json| json.len());
        if structured_bytes > max_bytes {
            // Structured values cannot be safely sliced, so omit them when they alone exceed
            // the budget. This keeps plugin outputs bounded without returning malformed JSON.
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

        // Split the remaining content budget across the head and tail. Each cut is
        // adjusted to a UTF-8 boundary, and the final string stays within the cap.
        let remaining = content_budget - marker.len();
        let head_budget = remaining / 2;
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

/// Authorization decision for a tool call.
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
        let out = ToolOutput::ok("é".repeat(100)); // 200 bytes
        let truncated = out.truncate_to(51);
        assert!(truncated.truncated);
        assert!(truncated.content.len() <= 51);
        // Must still be valid UTF-8 (it is, because String).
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
        assert!(def["parameters"]["type"] == "object");
    }
}
