use serde::{Deserialize, Serialize};

use crate::letta::error::{LettaError, LettaResult};

pub use phoenix_surreal_engine::config::SurrealEndpoint;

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
        self.endpoint
            .validate_client()
            .map_err(LettaError::Config)?;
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
