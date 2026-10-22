//! Code Mode: the model writes a program that calls Phoenix tools.
//!
//! In the ordinary tool-calling shape the model asks for one operation, waits for its
//! result, and then decides what to do next. Every step costs a full inference pass and
//! every intermediate result lands in the model's context. Code Mode moves that
//! intermediate logic into a program: the model writes JavaScript, the program composes
//! the calls, filters the results and shapes the answer, and only the final value reaches
//! the context.
//!
//! The crate owns three things:
//!
//! * [`javascript`] — the sandboxed runtime that evaluates the program.
//! * [`catalog`] — the description of the tools the program may reach.
//! * [`scan`] — the static read of a program, used to decide which tools the program names.
//!
//! It owns none of the authorization. The host supplies a [`javascript::ToolCallback`] and
//! decides, for every call the program makes, whether that call may run. A program can
//! only ever reach the tools the host offers it.

pub mod catalog;
pub mod javascript;
pub mod scan;

use std::time::Duration;

pub use catalog::{function_details, list_functions, CallableTool};
pub use scan::{scan_script, ScriptScan};

use javascript::ToolCallback;
use tokio_util::sync::CancellationToken;

/// How Code Mode is applied to a turn.
///
/// The three modes differ in how much of the catalogue the model sees directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeModeMode {
    /// Code Mode is not offered. The model calls tools the ordinary way.
    Off,
    /// Code Mode is offered *beside* the ordinary tools.
    ///
    /// The model may write a program or call a tool directly. This is the safe way to try
    /// Code Mode: nothing is taken away, and the model can compare the two shapes.
    Bridge,
    /// Code Mode *replaces* the ordinary tool listing.
    ///
    /// The model sees the program tool and reaches everything else through it. This is
    /// where the context saving is real, because the catalogue no longer has to be sent
    /// with every request.
    Full,
}

impl CodeModeMode {
    /// The name used in configuration.
    pub fn as_str(self) -> &'static str {
        match self {
            CodeModeMode::Off => "off",
            CodeModeMode::Bridge => "bridge",
            CodeModeMode::Full => "full",
        }
    }

    /// Parse a configured mode. An unknown mode is an error rather than a silent
    /// fallback: an operator who asked for `full` and got `off` would have no way to
    /// tell.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "false" | "disabled" => Some(CodeModeMode::Off),
            "bridge" | "on" | "enabled" => Some(CodeModeMode::Bridge),
            "full" | "replace" => Some(CodeModeMode::Full),
            _ => None,
        }
    }

    /// Whether the program tool is offered at all.
    pub fn is_enabled(self) -> bool {
        !matches!(self, CodeModeMode::Off)
    }
}

/// The Code Mode settings.
#[derive(Debug, Clone)]
pub struct CodeModeConfig {
    /// How Code Mode is applied. Off by default.
    pub mode: CodeModeMode,
    /// How long one program may run.
    pub timeout_ms: u64,
    /// The largest output one program may produce, in bytes.
    pub max_output_bytes: usize,
    /// The largest program the model may submit, in bytes.
    pub max_code_bytes: usize,
    /// How many programs may run at once.
    pub worker_slots: usize,
}

impl Default for CodeModeConfig {
    fn default() -> Self {
        Self {
            mode: CodeModeMode::Off,
            timeout_ms: 120_000,
            max_output_bytes: javascript::OUTPUT_LIMIT,
            max_code_bytes: 128 * 1024,
            worker_slots: 4,
        }
    }
}

impl CodeModeConfig {
    /// The wall-clock budget for one program.
    pub fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms)
    }

    /// The number of concurrent programs this configuration allows.
    pub fn slots(&self) -> usize {
        self.worker_slots.max(1)
    }
}

/// The instructions the model is given about the program tool.
///
/// The wording is the contract: the program defines one async function, awaits every
/// call, and reaches the outside world only through `tools.call`.
pub const INSTRUCTIONS: &str = "\
Write JavaScript that defines an async function run() and returns only what the next step needs. \
Call Phoenix tools with `await tools.call(\"tool_name\", { ... })`. Discover the exact tool names \
with the code_mode tool's `list_functions` operation and their argument schemas with \
`get_function_details`. Await every tool call, and batch independent calls with \
`Promise.all`. The program has no filesystem, shell, network, package or environment access: \
`tools.call` is the only way to reach anything. A tool that needs an approval must be called \
directly instead of from inside a program.";

/// Run one program with the host's tool callback.
///
/// `cancellation` stops the program. `dispatch` stops the calls the program made: it is
/// cancelled when the program ends, so a call the program abandoned does not keep
/// running, and it is cancelled when the program is cancelled, so the calls stop with it.
/// The host must use the same token for both, or an abandoned call outlives its program.
pub async fn execute(
    code: String,
    callback: ToolCallback,
    config: &CodeModeConfig,
    cancellation: CancellationToken,
    dispatch: CancellationToken,
) -> Result<String, String> {
    if code.len() > config.max_code_bytes {
        return Err(format!(
            "program is {} bytes, which is over the {} byte limit",
            code.len(),
            config.max_code_bytes
        ));
    }
    javascript::execute(
        code,
        callback,
        config.timeout(),
        cancellation,
        dispatch,
        config.max_output_bytes,
        slots(config.slots()),
    )
    .await
}

/// The semaphore that bounds how many programs run at once.
///
/// The semaphore is per slot count rather than global, so one runtime cannot starve
/// another.
fn slots(count: usize) -> std::sync::Arc<tokio::sync::Semaphore> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static REGISTRY: OnceLock<Mutex<HashMap<usize, std::sync::Arc<tokio::sync::Semaphore>>>> =
        OnceLock::new();
    let registry = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let mut registry = registry.lock().unwrap_or_else(|error| error.into_inner());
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

    #[tokio::test]
    async fn a_program_over_the_code_limit_is_refused() {
        let config = CodeModeConfig {
            max_code_bytes: 10,
            ..CodeModeConfig::default()
        };
        let result = crate::execute(
            "async function run() { return 1; }".into(),
            std::sync::Arc::new(|_, _| Box::pin(async { Ok(serde_json::Value::Null) })),
            &config,
            tokio_util::sync::CancellationToken::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await;
        assert!(result.unwrap_err().contains("byte limit"));
    }
}
