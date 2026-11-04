//! Error types for the swarms orchestration layer.
//!
//! Mirrors `swarms/schemas/agent_errors.py`: every failure mode an agent or a
//! multi-agent structure can hit gets a distinct variant so callers (and the
//! fallback-model chain) can decide what is retryable versus fatal.

use thiserror::Error;

/// Errors produced by agents, structures, stores, and LLM adapters.
#[derive(Debug, Error)]
pub enum SwarmsError {
    /// An LLM call failed on a specific model after exhausting retries.
    #[error("llm call failed for model '{model}': {message}")]
    Llm { model: String, message: String },

    /// Invalid configuration (bad flow string, missing agents, zero loops, ...).
    #[error("invalid configuration: {0}")]
    Invalid(String),

    /// A referenced entity (agent, conversation, run, memory) does not exist.
    #[error("not found: {0}")]
    NotFound(String),

    /// Generic storage backend failure.
    #[error("storage error: {0}")]
    Storage(String),

    /// SurrealDB-specific failure.
    #[error("surrealdb error: {0}")]
    Surreal(String),

    /// Tool invocation failed after exhausting its retry budget.
    #[error("tool '{tool}' failed after {attempts} attempt(s): {message}")]
    ToolExecution {
        tool: String,
        attempts: u32,
        message: String,
    },

    /// An agent run failed (wraps the underlying cause for swarm-level reporting).
    #[error("agent '{agent}' failed: {message}")]
    Agent { agent: String, message: String },

    /// A multi-agent structure failed mid-run.
    #[error("swarm run failed: {0}")]
    Run(String),

    /// Output could not be parsed into the requested shape (structured output, routes, plans).
    #[error("parse error: {0}")]
    Parse(String),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Remote HTTP channel failure.
    #[error("http error: {0}")]
    Http(String),
}

impl SwarmsError {
    /// Convenience constructor for [`SwarmsError::Llm`].
    pub fn llm(model: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Llm {
            model: model.into(),
            message: message.into(),
        }
    }

    /// Convenience constructor for [`SwarmsError::Invalid`].
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    /// Convenience constructor for [`SwarmsError::ToolExecution`].
    pub fn tool(tool: impl Into<String>, attempts: u32, message: impl Into<String>) -> Self {
        Self::ToolExecution {
            tool: tool.into(),
            attempts,
            message: message.into(),
        }
    }

    /// True when the error came from the LLM layer (used by fallback-model chains).
    pub fn is_llm(&self) -> bool {
        matches!(self, SwarmsError::Llm { .. })
    }
}

/// Crate-wide result alias.
pub type Result<T> = std::result::Result<T, SwarmsError>;
