//! Where the datastore lives.
//!
//! Three answers, and they mean three different things about who owns the data:
//!
//! * **Memory** — the datastore lives in RAM and dies with the process. It is what
//!   the tests use.
//! * **Local** — Phoenix owns a directory and keeps the data in it.
//! * **Remote** — a SurrealDB server owns the data and Phoenix connects to it.
//!
//! The choice is the operator's, and it is made once: the configuration names the
//! endpoint and the layer uses it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::letta::error::{LettaError, LettaResult};

/// Where the datastore is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SurrealEndpoint {
    /// In memory only.
    Memory,
    /// A directory Phoenix owns.
    Local {
        /// The directory.
        path: PathBuf,
    },
    /// A SurrealDB server.
    Remote {
        /// The server's URL.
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
    /// The URL the engine connects to.
    pub fn as_url(&self) -> String {
        match self {
            SurrealEndpoint::Memory => "memory".to_string(),
            SurrealEndpoint::Local { path } => format!("surrealkv://{}", path.display()),
            SurrealEndpoint::Remote { url } => url.clone(),
        }
    }
}

/// The datastore's configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurrealConfig {
    /// Where the datastore is.
    pub endpoint: SurrealEndpoint,
    /// The namespace. One per installation.
    pub namespace: String,
    /// The database inside the namespace. One per installation.
    pub database: String,
    /// The user to sign in as. `root` owns the schema.
    pub username: Option<String>,
    /// The password. Never written to the log.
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
    /// Check the configuration before the engine is opened.
    ///
    /// A namespace or a database that is empty would select nothing, and the
    /// failure would surface as a missing table rather than as a configuration
    /// error, so it is caught here.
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
