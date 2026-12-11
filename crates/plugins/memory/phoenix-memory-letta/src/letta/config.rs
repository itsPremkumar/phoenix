use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::letta::error::{LettaError, LettaResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SurrealEndpoint {
    Local {
        path: PathBuf,
    },
    Remote {
        url: String,
    },
}

impl SurrealEndpoint {
    pub fn as_url(&self) -> String {
        match self {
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
