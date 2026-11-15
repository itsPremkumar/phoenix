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
    /// Bounded RAM cache (in MB) for `DISKANN` vector indexes on local hardware.
    #[serde(default)]
    pub diskann_cache_size_mb: Option<usize>,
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
            diskann_cache_size_mb: Some(64),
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
    /// Apply the `PHOENIX_SURREAL_*` environment overrides.
    ///
    /// This is what makes a container or a hosted installation configurable without
    /// editing TOML: the deployment sets the environment and Phoenix connects to that
    /// datastore. Each variable overrides the matching key in `[database.surreal]`:
    ///
    /// | Variable | Key |
    /// |---|---|
    /// | `PHOENIX_SURREAL_ENDPOINT` | `endpoint` (`ws://` or `wss://`) |
    /// | `PHOENIX_SURREAL_PATH` | `path` (an embedded datastore directory) |
    /// | `PHOENIX_SURREAL_NAMESPACE` | `namespace` |
    /// | `PHOENIX_SURREAL_DATABASE` | `database` |
    /// | `PHOENIX_SURREAL_USERNAME` | `username` |
    /// | `PHOENIX_SURREAL_PASSWORD` | `password` (a literal or a reference) |
    ///
    /// A location variable replaces the configured location completely: setting
    /// `PHOENIX_SURREAL_ENDPOINT` clears a configured `path`, and the other way round,
    /// so the two can never disagree. Setting both at once is refused rather than
    /// resolved by precedence, because a deployment that does both meant one of them.
    pub fn apply_env_overrides(&mut self) -> Result<(), String> {
        let endpoint = non_empty_var("PHOENIX_SURREAL_ENDPOINT");
        let path = non_empty_var("PHOENIX_SURREAL_PATH");
        match (endpoint, path) {
            (Some(_), Some(_)) => {
                return Err("set PHOENIX_SURREAL_ENDPOINT or PHOENIX_SURREAL_PATH, not both".into())
            }
            (Some(endpoint), None) => {
                self.endpoint = Some(endpoint);
                self.path = None;
            }
            (None, Some(path)) => {
                self.path = Some(path);
                self.endpoint = None;
            }
            (None, None) => {}
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_NAMESPACE") {
            self.namespace = value;
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_DATABASE") {
            self.database = value;
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_USERNAME") {
            self.username = Some(value);
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_PASSWORD") {
            self.password = Some(value);
        }
        Ok(())
    }

    /// Resolve `env:NAME`, `$NAME`, `${NAME}` and `file:/path` references in the
    /// credentials, so a configuration file never has to hold a SurrealDB password.
    ///
    /// The rules match the rest of Phoenix's configuration: an unresolved environment
    /// reference is an error, not an empty password, and a plain value is a literal.
    pub fn resolve_credentials(&mut self) -> Result<(), String> {
        if let Some(username) = self.username.as_deref() {
            self.username = Some(
                resolve_reference(username)
                    .map_err(|error| format!("database.surreal.username: {error}"))?,
            );
        }
        if let Some(password) = self.password.as_deref() {
            self.password = Some(
                resolve_reference(password)
                    .map_err(|error| format!("database.surreal.password: {error}"))?,
            );
        }
        Ok(())
    }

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

/// Read an environment variable, treating an empty value as unset.
fn non_empty_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Expand one configuration reference.
///
/// `env:NAME`, `$NAME` and `${NAME}` read the environment variable; `file:/path`
/// reads a file and trims it. Anything else is a literal. An unset variable is
/// refused instead of silently becoming an empty credential.
fn resolve_reference(raw: &str) -> Result<String, String> {
    let reference = raw.trim();
    let variable = reference
        .strip_prefix("env:")
        .or_else(|| {
            reference
                .strip_prefix("${")
                .and_then(|rest| rest.strip_suffix('}'))
        })
        .or_else(|| reference.strip_prefix('$'));
    if let Some(name) = variable {
        let name = name.trim();
        if name.is_empty() {
            return Err("the environment reference names no variable".into());
        }
        return match std::env::var(name) {
            Ok(value) if !value.trim().is_empty() => Ok(value),
            _ => Err(format!(
                "the environment variable {name} is not set or is empty"
            )),
        };
    }
    if let Some(path) = reference.strip_prefix("file:") {
        let value = std::fs::read_to_string(path.trim())
            .map_err(|error| format!("the secret file {path} cannot be read: {error}"))?;
        let value = value.trim();
        if value.is_empty() {
            return Err(format!("the secret file {path} is empty"));
        }
        return Ok(value.to_string());
    }
    Ok(reference.to_string())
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
    fn credential_references_are_expanded_and_missing_variables_are_refused() {
        const VARIABLE: &str = "PHOENIX_SURREAL_TEST_PASSWORD_8F2C";
        std::env::set_var(VARIABLE, "resolved-from-the-environment");

        let mut settings = DatabaseSettings {
            username: Some("root".into()),
            password: Some(format!("env:{VARIABLE}")),
            ..DatabaseSettings::default()
        };
        settings
            .resolve_credentials()
            .expect("the reference resolves");
        assert_eq!(
            settings.password.as_deref(),
            Some("resolved-from-the-environment")
        );

        settings.password = Some("env:PHOENIX_SURREAL_TEST_ABSENT_8F2C".into());
        assert!(settings.resolve_credentials().is_err());

        settings.password = Some("${PHOENIX_SURREAL_TEST_ABSENT_8F2C}".into());
        assert!(settings.resolve_credentials().is_err());

        settings.password = Some("a-literal-password".into());
        settings.resolve_credentials().expect("a literal is kept");
        assert_eq!(settings.password.as_deref(), Some("a-literal-password"));

        std::env::remove_var(VARIABLE);
    }

    #[test]
    fn environment_overrides_replace_the_datastore_location() {
        std::env::set_var("PHOENIX_SURREAL_ENDPOINT", "ws://127.0.0.1:8000");
        std::env::set_var("PHOENIX_SURREAL_NAMESPACE", "test-ns");
        std::env::set_var("PHOENIX_SURREAL_DATABASE", "test-db");
        std::env::set_var("PHOENIX_SURREAL_USERNAME", "root");
        std::env::set_var("PHOENIX_SURREAL_PASSWORD", "a-literal-password");
        std::env::remove_var("PHOENIX_SURREAL_PATH");

        let mut settings = DatabaseSettings {
            path: Some("embedded.surrealdb".into()),
            ..DatabaseSettings::default()
        };
        settings.apply_env_overrides().expect("the overrides apply");

        // The endpoint replaces the configured directory instead of conflicting with it.
        assert_eq!(settings.path, None);
        assert_eq!(settings.endpoint.as_deref(), Some("ws://127.0.0.1:8000"));
        assert_eq!(settings.namespace, "test-ns");
        assert_eq!(settings.database, "test-db");
        assert_eq!(settings.username.as_deref(), Some("root"));
        let config = SurrealConfig::from_settings(&settings).expect("the override is valid");
        assert_eq!(
            config.endpoint,
            SurrealEndpoint::Remote {
                url: "ws://127.0.0.1:8000".into()
            }
        );

        // Both environment locations at once are a configuration mistake, not a precedence
        // puzzle.
        std::env::set_var("PHOENIX_SURREAL_PATH", "embedded.surrealdb");
        assert!(settings.apply_env_overrides().is_err());
        std::env::remove_var("PHOENIX_SURREAL_PATH");

        for name in [
            "PHOENIX_SURREAL_ENDPOINT",
            "PHOENIX_SURREAL_NAMESPACE",
            "PHOENIX_SURREAL_DATABASE",
            "PHOENIX_SURREAL_USERNAME",
            "PHOENIX_SURREAL_PASSWORD",
        ] {
            std::env::remove_var(name);
        }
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
