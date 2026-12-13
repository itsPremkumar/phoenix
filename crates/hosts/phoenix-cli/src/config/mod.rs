use anyhow::Result;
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
