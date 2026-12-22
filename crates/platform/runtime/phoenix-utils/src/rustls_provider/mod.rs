use std::sync::Once;

// ring verifies ECDSA P-256 and P-384, not P-521. Assert the strongest
// scheme ring actually supports so this documents the real ceiling.
const REQUIRED_SIGNATURE_SCHEME: rustls::SignatureScheme =
    rustls::SignatureScheme::ECDSA_NISTP384_SHA384;

/// Installs the ring crypto provider once and checks its signature support.
///
/// # Panics
///
/// Panics when the installed provider does not support the required signature
/// scheme.
pub fn ensure_rustls_crypto_provider() {
    static RUSTLS_PROVIDER_INIT: Once = Once::new();
    RUSTLS_PROVIDER_INIT.call_once(|| {
        #[expect(deprecated, reason = "rustls 0.23.49 deprecates ring::default_provider in favour of the aws-lc-rs backend, which this workspace does not enable; tracked as a follow-up")]
        let provider = rustls::crypto::ring::default_provider();
        if provider.install_default().is_err() {
            return;
        }

        if let Some(provider) = rustls::crypto::CryptoProvider::get_default() {
            assert!(
                provider_supports_required_signature_scheme(provider),
                "installed rustls crypto provider must support {REQUIRED_SIGNATURE_SCHEME:?}"
            );
        }
    });
}

fn provider_supports_required_signature_scheme(provider: &rustls::crypto::CryptoProvider) -> bool {
    provider
        .signature_verification_algorithms
        .supported_schemes()
        .contains(&REQUIRED_SIGNATURE_SCHEME)
}
