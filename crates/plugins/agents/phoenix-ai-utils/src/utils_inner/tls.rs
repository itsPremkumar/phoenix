use std::sync::{Arc, LazyLock, OnceLock};

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;

static NATIVE_CERTS: LazyLock<Vec<CertificateDer<'static>>> = LazyLock::new(|| {
    let mut roots = rustls::RootCertStore::empty();
    let mut certs = Vec::new();
    for cert in rustls_native_certs::load_native_certs().certs {
        if roots.add(cert.clone()).is_ok() {
            certs.push(cert);
        }
    }
    certs
});

static EXTRA_CERTS: LazyLock<Vec<CertificateDer<'static>>> = LazyLock::new(|| {
    let Some(path) = std::env::var_os("NODE_EXTRA_CA_CERTS") else {
        return Vec::new();
    };
    let mut certs = Vec::new();
    let loaded = (|| -> anyhow::Result<()> {
        let mut roots = rustls::RootCertStore::empty();
        for cert in CertificateDer::pem_file_iter(&path)? {
            let cert = cert?;
            roots.add(cert.clone())?;
            certs.push(cert);
        }
        anyhow::ensure!(!certs.is_empty(), "empty CA bundle");
        Ok(())
    })();
    if let Err(error) = loaded {
        tracing::warn!(
            path = %path.display(),
            error = %error,
            "NODE_EXTRA_CA_CERTS could not be fully loaded; keeping certificates loaded before the error"
        );
    }
    certs
});

pub fn http_client_builder() -> Result<reqwest::ClientBuilder, String> {
    let roots = NATIVE_CERTS
        .iter()
        .chain(EXTRA_CERTS.iter())
        .map(|cert| {
            reqwest::Certificate::from_der(cert)
                .map_err(|error| format!("could not parse a configured CA certificate: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(reqwest::Client::builder().tls_certs_only(roots))
}

static WS_CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();

fn build_ws_config() -> anyhow::Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(NATIVE_CERTS.iter().cloned());
    roots.add_parsable_certificates(EXTRA_CERTS.iter().cloned());
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = rustls::crypto::CryptoProvider::get_default()
        .cloned()
        .ok_or_else(|| {
            anyhow::anyhow!("the process-level rustls crypto provider is not installed")
        })?;
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| anyhow::anyhow!("default TLS protocol versions are unusable: {error}"))?;
    Ok(Arc::new(
        builder.with_root_certificates(roots).with_no_client_auth(),
    ))
}

pub fn websocket_connector() -> tokio_tungstenite::Connector {
    if let Some(config) = WS_CONFIG.get() {
        return tokio_tungstenite::Connector::Rustls(Arc::clone(config));
    }
    match build_ws_config() {
        Ok(config) => {
            let cached = WS_CONFIG.get_or_init(|| config);
            tokio_tungstenite::Connector::Rustls(Arc::clone(cached))
        }
        Err(error) => {
            // A plain connector still refuses `wss` URLs in tokio-tungstenite,
            // so a missing provider fails closed instead of downgrading TLS.
            tracing::error!(
                %error,
                "rustls WebSocket configuration is unavailable; wss connections will be refused"
            );
            tokio_tungstenite::Connector::Plain
        }
    }
}
