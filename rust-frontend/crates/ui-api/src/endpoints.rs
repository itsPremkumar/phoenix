//! Endpoint discovery from the shared `config/endpoints.json`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use ui_core::config::ApiSettings;

use crate::error::ApiError;

/// Environment variable that overrides the endpoint file location.
pub const ENDPOINTS_FILE_ENV: &str = "PHOENIX_ENDPOINTS_FILE";

/// Host and gateway port resolved from the shared endpoint file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointConfig {
    /// Host name or address the gateway listens on.
    pub host: String,
    /// Port the Phoenix gateway listens on.
    pub phoenix_port: u16,
}

/// Relevant fields of the shared endpoint file.
///
/// Unknown keys (schema reference, other services) are ignored on purpose.
#[derive(Debug, Deserialize)]
struct EndpointFile {
    host: String,
    phoenix: u16,
}

/// Resolver for the Phoenix gateway endpoint.
#[derive(Debug)]
pub struct EndpointSource;

impl EndpointSource {
    /// Resolves the gateway endpoint from the shared endpoint file.
    ///
    /// `PHOENIX_ENDPOINTS_FILE` takes precedence when it is set; a relative
    /// value is resolved against `workspace_root`. Otherwise
    /// `settings.endpoints_file` is read relative to `workspace_root`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Configuration`] when the endpoint file cannot be
    /// read or parsed, or when it does not describe a usable endpoint.
    pub fn resolve(
        settings: &ApiSettings,
        workspace_root: &Path,
    ) -> Result<EndpointConfig, ApiError> {
        let path = endpoints_path(settings, workspace_root);
        let source = fs::read_to_string(&path).map_err(|error| ApiError::Configuration {
            field: "endpoints_file".to_owned(),
            message: format!("failed to read `{}`: {error}", path.display()),
        })?;
        let file: EndpointFile =
            serde_json::from_str(&source).map_err(|error| ApiError::Configuration {
                field: "endpoints_file".to_owned(),
                message: format!("failed to parse `{}`: {error}", path.display()),
            })?;
        let endpoint = EndpointConfig {
            host: file.host,
            phoenix_port: file.phoenix,
        };
        endpoint.validate()?;
        Ok(endpoint)
    }
}

impl EndpointConfig {
    /// Checks that the endpoint can form a gateway base URL.
    fn validate(&self) -> Result<(), ApiError> {
        if self.host.trim().is_empty() {
            return Err(ApiError::Configuration {
                field: "host".to_owned(),
                message: "must not be empty".to_owned(),
            });
        }
        if self.phoenix_port == 0 {
            return Err(ApiError::Configuration {
                field: "phoenix".to_owned(),
                message: "must be greater than zero".to_owned(),
            });
        }
        Ok(())
    }
}

/// Location of the endpoint file, honouring the environment override.
fn endpoints_path(settings: &ApiSettings, workspace_root: &Path) -> PathBuf {
    match env::var_os(ENDPOINTS_FILE_ENV) {
        Some(value) => {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                workspace_root.join(path)
            }
        }
        None => workspace_root.join(&settings.endpoints_file),
    }
}
