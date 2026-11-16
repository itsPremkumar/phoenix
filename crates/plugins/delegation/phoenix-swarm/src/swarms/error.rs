use thiserror::Error;

#[derive(Debug, Error)]
pub enum SwarmsError {
    #[error("llm call failed for model '{model}': {message}")]
    Llm { model: String, message: String },

    #[error("invalid configuration: {0}")]
    Invalid(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("surrealdb error: {0}")]
    Surreal(String),

    #[error("tool '{tool}' failed after {attempts} attempt(s): {message}")]
    ToolExecution {
        tool: String,
        attempts: u32,
        message: String,
    },

    #[error("agent '{agent}' failed: {message}")]
    Agent { agent: String, message: String },

    #[error("swarm run failed: {0}")]
    Run(String),

    #[error("parse error: {0}")]
    Parse(String),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("http error: {0}")]
    Http(String),
}

impl SwarmsError {
    pub fn llm(model: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Llm {
            model: model.into(),
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn tool(tool: impl Into<String>, attempts: u32, message: impl Into<String>) -> Self {
        Self::ToolExecution {
            tool: tool.into(),
            attempts,
            message: message.into(),
        }
    }

    pub fn is_llm(&self) -> bool {
        matches!(self, SwarmsError::Llm { .. })
    }
}

pub type Result<T> = std::result::Result<T, SwarmsError>;
