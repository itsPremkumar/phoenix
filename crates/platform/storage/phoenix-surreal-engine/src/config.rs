use std::path::PathBuf;

use serde::{Deserialize, Serialize};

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
    // Server-first: a fresh install connects to the supervised shared store
    // (the sidecar `surreal.exe`) instead of opening a local SurrealKV file
    // directly. Direct file access stays available via an explicit
    // `database.surreal.path` and remains the sidecar's own mode.
    //
    // Last-resort default only: callers supply the configured endpoint from
    // `config/endpoints.json` (via `phoenix_config::ports::surreal_endpoint`)
    // or `PHOENIX_SURREAL_ENDPOINT` before reaching this layer. This crate sits
    // below `phoenix-config` in the graph (`phoenix-config` depends on
    // `phoenix-storage-surrealdb`, which depends on this crate), so it cannot
    // call into that resolver without a dependency cycle. The fallback literal
    // below is therefore mirrored in `scripts/check-endpoint-drift.ps1`'s
    // documented allow-list; it is not a second source of truth.
    fn default() -> Self {
        Self::Remote {
            url: "ws://127.0.0.1:8000".to_string(),
        }
    }
}

impl SurrealEndpoint {
    pub fn as_url(&self) -> String {
        match self {
            Self::Memory => "memory".to_string(),
            Self::Local { path } => format!("surrealkv://{}", path.display()),
            Self::Remote { url } => url.clone(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SurrealConfig {
    pub endpoint: SurrealEndpoint,
    #[serde(default = "default_namespace")]
    pub namespace: String,
    #[serde(default = "default_database")]
    pub database: String,
    #[serde(default)]
    pub username: Option<String>,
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

fn non_empty_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Compatibility shim: delegates to the shared canonical resolver while
/// preserving this module's historical error strings for existing callers.
fn resolve_reference(raw: &str) -> Result<String, String> {
    if let phoenix_security::SecretReference::Environment(name) =
        phoenix_security::classify_reference(raw)
    {
        if name.trim().is_empty() {
            return Err("the environment reference names no variable".into());
        }
    }
    match phoenix_security::resolve_reference(raw) {
        Ok(value) => Ok(value),
        Err(phoenix_security::SecretError::MissingEnv(name)) => Err(format!(
            "the environment variable {name} is not set or is empty"
        )),
        Err(phoenix_security::SecretError::File { path, message }) => Err(format!(
            "the secret file {path} cannot be read: {message}"
        )),
        Err(phoenix_security::SecretError::EmptyFile(path)) => {
            Err(format!("the secret file {path} is empty"))
        }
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

    // Endpoint literals in this module are expected-value fixtures: asserting
    // the documented fallback with the same resolver under test would be
    // tautological. They are covered by the config.rs allow-list entry in
    // scripts/check-endpoint-drift.ps1 for that reason.

    #[test]
    fn default_phoenix_settings_resolve_to_the_shared_server_store() {
        let config = SurrealConfig::from_settings(&DatabaseSettings::default())
            .expect("default settings resolve");

        assert_eq!(
            config.endpoint,
            SurrealEndpoint::Remote {
                url: "ws://127.0.0.1:8000".to_string()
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
