use anyhow::{Context, Result};
use phoenix_config::{Config, ConfigError};

pub mod auth;
pub mod execpolicy;
pub mod features;
pub mod login;
pub mod mcp;
pub mod models;
pub mod plugins;
pub mod secrets;

/// Load the operator configuration, falling back to defaults when no
/// configuration file exists; any other load error is propagated.
pub(crate) fn load_config() -> Result<Config> {
    match Config::load() {
        Ok(config) => Ok(config),
        Err(ConfigError::NotFound(_)) => Ok(Config::default()),
        Err(error) => Err(error.into()),
    }
}

/// Host to dial for the local API.
///
/// A wildcard bind (`0.0.0.0`, `::`) listens on every interface, but it is not
/// an address a client can connect to; dial loopback instead. The same
/// normalization is used by the model-config status command.
pub(crate) fn connect_host(bind: &str) -> &str {
    let bind = bind.trim();
    if bind.is_empty() || matches!(bind, "0.0.0.0" | "::" | "[::]") {
        "127.0.0.1"
    } else {
        bind
    }
}

/// Base URL of the local Phoenix API (`http://host:port`).
pub(crate) fn server_base_url(config: &Config) -> String {
    format!(
        "http://{}:{}",
        connect_host(&config.server.bind),
        config.server.port
    )
}

/// Resolve the bearer credential the CLI presents to the local API.
///
/// `[server] api_token` wins, then the session stored by `phoenix auth login`.
/// Unlike `login::api_credential`, this takes the already-loaded configuration
/// and propagates a failure instead of silently reporting a configured token
/// as missing.
pub(crate) fn api_credential(config: &Config) -> Result<Option<String>> {
    let configured = config
        .server
        .api_token
        .as_ref()
        .map(|token| token.expose().trim().to_string())
        .filter(|token| !token.is_empty());
    if configured.is_some() {
        return Ok(configured);
    }
    let session =
        crate::login::load_session().context("the stored Phoenix session could not be read")?;
    Ok(session
        .map(|(_, token)| token)
        .filter(|token| !token.trim().is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wildcard_bind_is_dialed_through_loopback() {
        assert_eq!(connect_host("0.0.0.0"), "127.0.0.1");
        assert_eq!(connect_host("::"), "127.0.0.1");
        assert_eq!(connect_host("[::]"), "127.0.0.1");
        assert_eq!(connect_host("  "), "127.0.0.1");
        assert_eq!(connect_host("127.0.0.1"), "127.0.0.1");
        assert_eq!(connect_host("192.168.1.5"), "192.168.1.5");
    }

    #[test]
    fn the_server_base_url_normalizes_a_wildcard_bind() {
        let mut config = Config::default();
        config.server.bind = "0.0.0.0".to_string();
        config.server.port = 9123;
        assert_eq!(server_base_url(&config), "http://127.0.0.1:9123");
        config.server.bind = "phoenix.example".to_string();
        assert_eq!(server_base_url(&config), "http://phoenix.example:9123");
    }

    #[test]
    fn a_configured_api_token_is_not_reported_as_missing() {
        let mut config = Config::default();
        config.server.api_token = Some(phoenix_security::Secret::new("  machine-token  "));
        let credential = api_credential(&config).expect("the configuration is readable");
        assert_eq!(credential.as_deref(), Some("machine-token"));
    }
}
