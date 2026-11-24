use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::letta::error::{LettaError, LettaResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SurrealEndpoint {
    Memory,
    Local {
        path: PathBuf,
    },
    Remote {
        url: String,
    },
}

impl Default for SurrealEndpoint {
    fn default() -> Self {
        Self::Local {
            path: PathBuf::from("phoenix.surrealdb"),
        }
    }
}

impl SurrealEndpoint {
    pub fn as_url(&self) -> String {
        match self {
            SurrealEndpoint::Memory => "memory".to_string(),
            SurrealEndpoint::Local { path } => format!("surrealkv://{}", path.display()),
            SurrealEndpoint::Remote { url } => url.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurrealConfig {
    pub endpoint: SurrealEndpoint,
    pub namespace: String,
    pub database: String,
    pub username: Option<String>,
    #[serde(default, skip_serializing)]
    pub password: Option<String>,
}

impl Default for SurrealConfig {
    fn default() -> Self {
        Self {
            endpoint: SurrealEndpoint::default(),
            namespace: "phoenix".to_string(),
            database: "phoenix".to_string(),
            username: None,
            password: None,
        }
    }
}

impl SurrealConfig {
    pub fn validate(&self) -> LettaResult<()> {
        if self.namespace.trim().is_empty() {
            return Err(LettaError::Config(
                "the datastore namespace may not be empty".to_string(),
            ));
        }
        if self.database.trim().is_empty() {
            return Err(LettaError::Config(
                "the datastore database may not be empty".to_string(),
            ));
        }
        Ok(())
    }
}
