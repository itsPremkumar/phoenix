#![forbid(unsafe_code)]
pub mod catalog;
pub mod javascript;
pub mod scan;

use std::time::Duration;

pub use catalog::{function_details, list_functions, CallableTool};
pub use scan::{scan_script, ScriptScan};

use javascript::ToolCallback;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeModeMode {
    Off,
    Bridge,
    Full,
}

impl CodeModeMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CodeModeMode::Off => "off",
            CodeModeMode::Bridge => "bridge",
            CodeModeMode::Full => "full",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "false" | "disabled" => Some(CodeModeMode::Off),
            "bridge" | "on" | "enabled" => Some(CodeModeMode::Bridge),
            "full" | "replace" => Some(CodeModeMode::Full),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_enabled(self) -> bool {
        !matches!(self, CodeModeMode::Off)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DynamicCallPolicy {
    #[default]
    Allow,
    RequireApproval,
    Deny,
}

impl DynamicCallPolicy {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DynamicCallPolicy::Allow => "allow",
            DynamicCallPolicy::RequireApproval => "require_approval",
            DynamicCallPolicy::Deny => "deny",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "allow" => Some(DynamicCallPolicy::Allow),
            "require_approval" => Some(DynamicCallPolicy::RequireApproval),
            "deny" => Some(DynamicCallPolicy::Deny),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CodeModeConfig {
    pub mode: CodeModeMode,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    pub max_code_bytes: usize,
    pub worker_slots: usize,
    pub dynamic_call_policy: DynamicCallPolicy,
    pub report: bool,
}

impl Default for CodeModeConfig {
    fn default() -> Self {
        Self {
            mode: CodeModeMode::Off,
            timeout_ms: 120_000,
            max_output_bytes: javascript::OUTPUT_LIMIT,
            max_code_bytes: 128 * 1024,
            worker_slots: 4,
            dynamic_call_policy: DynamicCallPolicy::Allow,
            report: false,
        }
    }
}

impl CodeModeConfig {
    #[must_use]
    pub fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms)
    }

    #[must_use]
    pub fn slots(&self) -> usize {
        self.worker_slots.max(1)
    }
}

pub const INSTRUCTIONS: &str = "\
Write JavaScript that defines an async function run() and returns only what the next step needs. \
Call Phoenix tools with `await tools.call(\"tool_name\", { ... })`. Discover the exact tool names \
with the code_mode tool's `list_functions` operation and their argument schemas with \
`get_function_details`. Await every tool call, and batch independent calls with \
`Promise.all`. The program has no filesystem, shell, network, package or environment access: \
`tools.call` is the only way to reach anything. A tool that needs an approval must be called \
directly instead of from inside a program.";

#[derive(Debug, Clone)]
pub struct ExecutionReport {
    pub scan: ScriptScan,
    pub output_bytes: usize,
}

impl ExecutionReport {
    #[must_use]
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "scan": {
                "named_tools": self.scan.named_tools.iter().collect::<Vec<_>>(),
                "dynamic_calls": self.scan.dynamic_calls,
                "call_count": self.scan.call_count,
            },
            "output_bytes": self.output_bytes,
        })
    }
}

/// # Errors
///
/// Returns an error when the JavaScript execution fails, is cancelled or times
/// out.
pub async fn execute(
    code: String,
    callback: ToolCallback,
    config: &CodeModeConfig,
    cancellation: CancellationToken,
    dispatch: CancellationToken,
) -> Result<String, String> {
    execute_with_report(code, callback, config, cancellation, dispatch)
        .await
        .map(|(output, _)| output)
}

/// # Errors
///
/// Returns an error when the program exceeds the code limit or the JavaScript
/// execution fails, is cancelled or times out.
pub async fn execute_with_report(
    code: String,
    callback: ToolCallback,
    config: &CodeModeConfig,
    cancellation: CancellationToken,
    dispatch: CancellationToken,
) -> Result<(String, ExecutionReport), String> {
    if code.len() > config.max_code_bytes {
        return Err(format!(
            "program is {} bytes, which is over the {} byte limit",
            code.len(),
            config.max_code_bytes
        ));
    }
    let scan = scan_script(&code);
    let output = javascript::execute(
        code,
        callback,
        config.timeout(),
        cancellation,
        dispatch,
        config.max_output_bytes,
        slots(config.slots()),
    )
    .await?;
    let output_bytes = output.len();
    Ok((output, ExecutionReport { scan, output_bytes }))
}

fn slots(count: usize) -> std::sync::Arc<tokio::sync::Semaphore> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static REGISTRY: OnceLock<Mutex<HashMap<usize, std::sync::Arc<tokio::sync::Semaphore>>>> =
        OnceLock::new();
    let registry = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let mut registry = registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    registry
        .entry(count)
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Semaphore::new(count)))
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip() {
        for mode in [CodeModeMode::Off, CodeModeMode::Bridge, CodeModeMode::Full] {
            assert_eq!(CodeModeMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(CodeModeMode::parse("unknown"), None);
        assert_eq!(CodeModeMode::parse("FULL"), Some(CodeModeMode::Full));
    }

    #[test]
    fn the_default_config_allows_calls_without_a_report() {
        let config = CodeModeConfig::default();
        assert_eq!(config.dynamic_call_policy, DynamicCallPolicy::Allow);
        assert!(!config.report);
    }

    #[test]
    fn policies_round_trip() {
        for policy in [
            DynamicCallPolicy::Allow,
            DynamicCallPolicy::RequireApproval,
            DynamicCallPolicy::Deny,
        ] {
            assert_eq!(DynamicCallPolicy::parse(policy.as_str()), Some(policy));
        }
        assert_eq!(
            DynamicCallPolicy::parse(" Require-Approval "),
            Some(DynamicCallPolicy::RequireApproval)
        );
        assert_eq!(DynamicCallPolicy::parse("sometimes"), None);
        assert_eq!(DynamicCallPolicy::default(), DynamicCallPolicy::Allow);
    }

    #[tokio::test]
    async fn a_report_counts_the_output_and_scans_the_program() {
        let config = CodeModeConfig::default();
        let callback: ToolCallback = std::sync::Arc::new(|_, _| {
            Box::pin(async { Ok(serde_json::Value::Null) })
        });
        let result = execute_with_report(
            "async function run() { return 'hello'; }".into(),
            callback,
            &config,
            CancellationToken::new(),
            CancellationToken::new(),
        )
        .await;
        assert!(result.is_ok());
        if let Ok((output, report)) = result {
            assert_eq!(report.output_bytes, output.len());
            assert_eq!(report.scan.call_count, 0);
            assert!(!report.scan.dynamic_calls);
            assert_eq!(
                report.to_value()["output_bytes"],
                serde_json::json!(output.len())
            );
        }
    }

    #[tokio::test]
    async fn a_program_over_the_code_limit_is_refused() {
        let config = CodeModeConfig {
            max_code_bytes: 10,
            ..CodeModeConfig::default()
        };
        let result = execute(
            "async function run() { return 1; }".into(),
            std::sync::Arc::new(|_, _| Box::pin(async { Ok(serde_json::Value::Null) })),
            &config,
            CancellationToken::new(),
            CancellationToken::new(),
        )
        .await;
        assert!(result.unwrap_err().contains("byte limit"));
    }
}
