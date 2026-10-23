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

impl SurrealConfig {
    /// Resolve the Phoenix database settings into the single SurrealDB connection
    /// configuration used by the server, CLI, migrations and maintenance tools.
    ///
    /// When no SurrealDB path or server endpoint is configured, derive a separate
    /// local datastore path from the legacy SQLite filename. Keeping it separate
    /// prevents an accidental attempt to open the SQLite file as SurrealKV.
    pub fn from_phoenix_database(
        database: &phoenix_config::DatabaseConfig,
    ) -> Result<Self, String> {
        let settings = &database.surreal;
        let endpoint = match (&settings.path, &settings.endpoint) {
            (Some(_), Some(_)) => {
                return Err(
                    "configure either database.surreal.path or database.surreal.endpoint, not both"
                        .to_string(),
                );
            }
            (Some(path), None) => SurrealEndpoint::Local {
                path: PathBuf::from(path),
            },
            (None, Some(url)) => SurrealEndpoint::Remote { url: url.clone() },
            (None, None) => SurrealEndpoint::Local {
                path: PathBuf::from(&database.url).with_extension("surrealdb"),
            },
        };

        Ok(Self {
            endpoint,
            namespace: settings.namespace.clone(),
            database: settings.database.clone(),
            username: settings.username.clone(),
            password: settings.password.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_phoenix_settings_resolve_to_a_separate_local_store() {
        let config =
            SurrealConfig::from_phoenix_database(&phoenix_config::DatabaseConfig::default())
                .expect("default settings resolve");

        assert_eq!(
            config.endpoint,
            SurrealEndpoint::Local {
                path: PathBuf::from("phoenix.surrealdb")
            }
        );
        assert_eq!(config.namespace, "phoenix");
        assert_eq!(config.database, "phoenix");
    }

    #[test]
    fn phoenix_settings_reject_ambiguous_path_and_endpoint() {
        let mut database = phoenix_config::DatabaseConfig::default();
        database.surreal.path = Some("local.db".to_string());
        database.surreal.endpoint = Some("ws://127.0.0.1:8000".to_string());

        assert!(SurrealConfig::from_phoenix_database(&database).is_err());
    }
}
