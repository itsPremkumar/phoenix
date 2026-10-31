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

/// Canonical persisted-connection settings, shared with application configuration.
/// Storage never imports the application configuration or a service crate.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseSettings {
    pub namespace: String,
    pub database: String,
    pub username: Option<String>,
    #[serde(skip_serializing)]
    pub password: Option<String>,
    pub path: Option<String>,
    pub endpoint: Option<String>,
}

impl Default for DatabaseSettings {
    fn default() -> Self {
        Self {
            namespace: default_namespace(),
            database: default_database(),
            username: None,
            password: None,
            path: None,
            endpoint: None,
        }
    }
}

impl std::fmt::Debug for DatabaseSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseSettings")
            .field("namespace", &self.namespace)
            .field("database", &self.database)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("path", &self.path)
            .field("endpoint", &self.endpoint)
            .finish()
    }
}

impl DatabaseSettings {
    /// Resolve local paths against the configuration directory before startup.
    /// This does not open, create, migrate, or otherwise modify the datastore.
    pub fn resolve_relative_to(&mut self, base: &std::path::Path) -> Result<(), String> {
        if self
            .path
            .as_deref()
            .is_some_and(|path| path.trim().is_empty())
        {
            return Err("database directory must not be empty".into());
        }
        if self.path.is_some() && self.endpoint.is_some() {
            return Err("configure a database directory or endpoint, not both".into());
        }
        if self.endpoint.is_some() {
            return Ok(());
        }
        let path = PathBuf::from(self.path.as_deref().unwrap_or("phoenix.surrealdb"));
        let resolved = if path.is_absolute() {
            path
        } else {
            base.join(path)
        };
        let resolved = std::path::absolute(resolved)
            .map_err(|error| format!("cannot resolve database directory: {error}"))?;
        self.path = Some(resolved.to_string_lossy().into_owned());
        Ok(())
    }
}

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
            path: PathBuf::from("phoenix.surrealdb"),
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
#[derive(Clone, Serialize, Deserialize)]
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

impl std::fmt::Debug for SurrealConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrealConfig")
            .field("endpoint", &self.endpoint)
            .field("namespace", &self.namespace)
            .field("database", &self.database)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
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
    /// Build the same validated connection configuration for every entry point.
    pub fn from_settings(settings: &DatabaseSettings) -> Result<Self, String> {
        for (name, raw) in [
            ("namespace", &settings.namespace),
            ("database", &settings.database),
        ] {
            if raw.trim().is_empty() || raw.len() > 128 {
                return Err(format!("database {name} must contain 1..128 bytes"));
            }
        }
        match (&settings.username, &settings.password) {
            (None, None) => {}
            (Some(user), Some(password)) if !user.trim().is_empty() && !password.is_empty() => {}
            _ => {
                return Err(
                    "database username and password must both be present and nonempty".into(),
                )
            }
        }
        let endpoint = match (&settings.path, &settings.endpoint) {
            (Some(_), Some(_)) => {
                return Err(
                    "configure either database.surreal.path or database.surreal.endpoint, not both"
                        .to_string(),
                );
            }
            (Some(path), None) if !path.trim().is_empty() => SurrealEndpoint::Local {
                path: PathBuf::from(path),
            },
            (Some(_), None) => return Err("database directory must not be empty".into()),
            (None, Some(raw)) => {
                let url = url::Url::parse(raw)
                    .map_err(|_| "invalid SurrealDB endpoint URL".to_string())?;
                if !matches!(url.scheme(), "ws" | "wss")
                    || url.host_str().is_none()
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err("SurrealDB endpoint must be a WebSocket URL without inline credentials, query, or fragment".into());
                }
                let loopback = url.host_str() == Some("localhost")
                    || url
                        .host_str()
                        .and_then(|host| {
                            host.trim_matches(['[', ']'])
                                .parse::<std::net::IpAddr>()
                                .ok()
                        })
                        .is_some_and(|ip| ip.is_loopback());
                if !loopback && (url.scheme() != "wss" || settings.username.is_none()) {
                    return Err(
                        "non-loopback SurrealDB connections require TLS and credentials".into(),
                    );
                }
                SurrealEndpoint::Remote { url: raw.clone() }
            }
            (None, None) => SurrealEndpoint::default(),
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
        let config = SurrealConfig::from_settings(&DatabaseSettings::default())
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
        let mut database = DatabaseSettings::default();
        database.path = Some("local.surrealdb".to_string());
        database.endpoint = Some("ws://127.0.0.1:8000".to_string());

        assert!(SurrealConfig::from_settings(&database).is_err());
    }

    #[test]
    fn connection_settings_fail_closed_and_redact_secrets() {
        let mut settings = DatabaseSettings::default();
        settings.username = Some("user".into());
        assert!(SurrealConfig::from_settings(&settings).is_err());
        settings.password = Some("private-test-value".into());
        assert!(!format!("{settings:?}").contains("private-test-value"));
        let config = SurrealConfig::from_settings(&settings).unwrap();
        assert!(!format!("{config:?}").contains("private-test-value"));
        settings.endpoint = Some("ws://database.example".into());
        assert!(SurrealConfig::from_settings(&settings).is_err());
        settings.endpoint = Some("wss://database.example".into());
        assert!(SurrealConfig::from_settings(&settings).is_ok());
        settings.endpoint = Some("wss://user:secret@database.example".into());
        assert!(SurrealConfig::from_settings(&settings).is_err());
    }

    #[test]
    fn path_resolution_does_not_turn_an_empty_path_into_a_valid_directory() {
        let mut settings = DatabaseSettings {
            path: Some("".into()),
            ..DatabaseSettings::default()
        };
        assert!(settings
            .resolve_relative_to(std::path::Path::new("."))
            .is_err());
    }
}
