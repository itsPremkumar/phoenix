use std::sync::Arc;

use phoenix_utils::rustls_provider::ensure_rustls_crypto_provider;
use rustls::ClientConfig;
use rustls_platform_verifier::ConfigVerifierExt;

pub fn build_windows_platform_tls_config() -> Result<Arc<ClientConfig>, rustls::Error> {
    ensure_rustls_crypto_provider();
    ClientConfig::with_platform_verifier().map(Arc::new)
}

#[cfg(test)]
#[path = "windows_tls_tests.rs"]
mod tests;
