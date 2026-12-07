#![forbid(unsafe_code)]
pub mod builtins;
pub mod executor;
pub mod model;
pub mod prompt;
pub mod tool_search;

pub use builtins::builtin_extension;
pub use executor::{ToolExecutor, ToolExecutorConfig};
pub use model::{GenerateRequest, ModelClient, ModelOutcome, ScriptedModelClient};
pub use tool_search::tool_search_extension;
