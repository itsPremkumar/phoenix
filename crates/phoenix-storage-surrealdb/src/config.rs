//! How Phoenix reaches its database.
//!
//! SurrealDB can be reached three ways, and Phoenix supports all three because the
//! right one depends on how the installation is deployed.
//!
//! | Deployment | Endpoint | Notes |
//! |---|---|---|
//! | A single process that owns the data | `Local` | The `SurrealKV` engine, pure Rust, no C compiler. One process, one directory |
//! | A local server with several Phoenix processes | `Remote` | `ws://` on loopback. Phoenix's CLI commands and the server then share one datastore |
//! | A test | `Memory` | Nothing is written to disk |

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Where the database is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SurrealEndpoint {
    /// In memory. Nothing survives the process, and nothing touches the disk.
    Memory,
    /// A local directory owned by the `SurrealKV` engine. Pure Rust.
    Local {
        /// The directory the datastore lives in.
        path: PathBuf,
    },
    /// A SurrealDB server. Phoenix talks to it over WebSocket.
    Remote {
        /// The server URL, for example `ws://127.0.0.1:8000`.
        url: String,
    },
}

impl Default for SurrealEndpoint {
    fn default() -> Self {
        Self::Local {
            path: PathBuf::from("phoenix.db"),
        }
    }
}

impl SurrealEndpoint {
    /// The endpoint string the `any` engine understands.
    pub fn as_url(&self) -> String {
        match self {
            Self::Memory => "memory".to_string(),
            Self::Local { path } => format!("surrealkv://{}", path.display()),
            Self::Remote { url } => url.clone(),
        }
    }
}

/// Everything Phoenix needs to open its database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurrealConfig {
    /// Where the database is.
    pub endpoint: SurrealEndpoint,
    /// The namespace. Phoenix uses one namespace per installation.
    #[serde(default = "default_namespace")]
    pub namespace: String,
    /// The database inside the namespace. Phoenix uses one database per installation.
    #[serde(default = "default_database")]
    pub database: String,
    /// The user to sign in as. `root` owns the schema.
    #[serde(default)]
    pub username: Option<String>,
    /// The password to sign in with. Never written to the log.
    #[serde(default, skip_serializing)]
    pub password: Option<String>,
}

fn default_namespace() -> String {
    "phoenix".to_string()
}

fn default_database() -> String {
    "phoenix".to_string()
}

impl Default for SurrealConfig {
    fn default() -> Self {
        Self {
            endpoint: SurrealEndpoint::default(),
            namespace: default_namespace(),
            database: default_database(),
            username: None,
            password: None,
        }
    }
}
