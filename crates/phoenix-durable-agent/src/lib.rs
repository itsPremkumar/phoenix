//! The durable agent loop for Phoenix Durable.
//!
//! Built-in task definitions (`px.generation`, `px.tool`, `px.compaction`),
//! the model client abstraction with a `phoenix-models` adapter plus a
//! scripted test client, steering/inbox draining, prompt assembly from
//! transcript entries, and the `tool_search` extension for deferred tools.

pub mod builtins;
pub mod executor;
pub mod model;
pub mod prompt;
pub mod tool_search;

pub use builtins::builtin_extension;
pub use executor::{ToolExecutor, ToolExecutorConfig};
pub use model::{GenerateRequest, ModelClient, ModelOutcome, ScriptedModelClient};
pub use tool_search::tool_search_extension;
