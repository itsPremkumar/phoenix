//! Integration tests for endpoint discovery and the Phoenix API client.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ui_api::client::ApiClient;
use ui_api::endpoints::EndpointSource;
use ui_api::error::ApiError;
use ui_core::config::{ApiSettings, UiConfig};

/// Repository root, three levels above this crate.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// API settings from the shared frontend configuration.
fn test_settings() -> Result<ApiSettings, ApiError> {
    UiConfig::defaults()
        .map(|config| config.api)
        .map_err(|error| ApiError::Configuration {
            field: "api".to_owned(),
            message: error.to_string(),
        })
}

/// Wraps an I/O error as a transport failure for the `?` operator.
fn transport(source: std::io::Error) -> ApiError {
    ApiError::Transport {
        path: "test".to_owned(),
        source: Box::new(source),
    }
}

/// Wraps an I/O error as a configuration failure for the `?` operator.
fn configuration(source: &std::io::Error) -> ApiError {
    ApiError::Configuration {
        field: "test".to_owned(),
        message: source.to_string(),
    }
}

#[tokio::test]
async fn reads_endpoint_from_shared_config() -> Result<(), ApiError> {
    let settings = test_settings()?;
    let endpoint = EndpointSource::resolve(&settings, &workspace_root())?;
    assert!(endpoint.phoenix_port > 0);
    Ok(())
}

#[tokio::test]
async fn server_error_maps_to_status_variant() -> Result<(), ApiError> {
    // Port 0 lets the operating system pick a free port: no port is hardcoded.
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(transport)?;
    let address = listener.local_addr().map_err(transport)?;
    tokio::spawn(async move {
        let router = axum::Router::new().route(
            "/api/ready",
            axum::routing::get(|| async {
                (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom")
            }),
        );
        if let Err(error) = axum::serve(listener, router).await {
            eprintln!("test server failed: {error}");
        }
    });
    let client = ApiClient::for_test(address)?;
    let result = client.get_json::<serde_json::Value>("/api/ready").await;
    assert!(
        matches!(result, Err(ApiError::Status { code, .. }) if code == reqwest::StatusCode::INTERNAL_SERVER_ERROR)
    );
    Ok(())
}

#[tokio::test]
async fn invalid_host_is_a_configuration_error() -> Result<(), ApiError> {
    let settings = test_settings()?;
    let valid = EndpointSource::resolve(&settings, &workspace_root())?;
    let workspace = TempWorkspace::new()?;
    let path = workspace.path().join(&settings.endpoints_file);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| configuration(&error))?;
    }
    let source = serde_json::json!({ "host": "", "phoenix": valid.phoenix_port });
    std::fs::write(&path, source.to_string()).map_err(|error| configuration(&error))?;
    let result = EndpointSource::resolve(&settings, workspace.path());
    assert!(matches!(result, Err(ApiError::Configuration { ref field, .. }) if field == "host"));
    Ok(())
}

/// Temporary directory that is removed when it goes out of scope.
struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new() -> Result<Self, ApiError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let index = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("phoenix-ui-api-{}-{index}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|error| configuration(&error))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.path) {
            eprintln!("failed to remove `{}`: {error}", self.path.display());
        }
    }
}
