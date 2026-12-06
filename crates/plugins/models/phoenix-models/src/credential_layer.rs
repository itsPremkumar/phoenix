//! Per-call provider credential resolution with pool failover.
//!
//! [`CredentialLayer`] is the runtime side of provider authentication: for a
//! provider id it picks the next healthy key from an optional
//! [`CredentialPool`], resolves it through a [`SecretCache`] (single-flight,
//! short TTL), and returns a [`ResolvedCredential`] carrying the
//! redaction-safe [`Secret`] type.
//!
//! The layer stores references only. A raw value exists solely inside the
//! returned `Secret`, and nothing in this module logs or formats one: the
//! manual `Debug` implementations print provider ids and references, and
//! `Secret`'s own `Debug` is `<redacted>`.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use phoenix_security::credential_pool::{CredentialPool, FailureKind};
use phoenix_security::secret_source::{Secret, SecretCache, SecretError, SecretRef};

/// A credential resolved for one provider call.
///
/// The value lives only in [`ResolvedCredential::secret`]; expose it at the
/// provider call boundary and nowhere else.
#[derive(Clone)]
pub struct ResolvedCredential {
    provider: String,
    reference: SecretRef,
    secret: Secret,
}

impl ResolvedCredential {
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// The reference the value was resolved from; safe to log.
    pub fn reference(&self) -> &SecretRef {
        &self.reference
    }

    /// The redaction-safe value.
    pub fn secret(&self) -> &Secret {
        &self.secret
    }
}

impl fmt::Debug for ResolvedCredential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResolvedCredential")
            .field("provider", &self.provider)
            .field("reference", &self.reference)
            // `Secret`'s Debug is fixed at `<redacted>`.
            .field("secret", &self.secret)
            .finish()
    }
}

/// Why a credential could not be produced.
///
/// Messages carry provider ids and secret references, never values.
#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    #[error("no credential is configured for provider `{0}`")]
    UnknownProvider(String),
    #[error("every credential for provider `{0}` is cooling down after a failure")]
    AllCoolingDown(String),
    #[error(
        "the credential `{reference}` for provider `{provider}` could not be resolved: {source}"
    )]
    Secret {
        provider: String,
        reference: SecretRef,
        #[source]
        source: SecretError,
    },
}

impl CredentialError {
    pub fn provider(&self) -> &str {
        match self {
            Self::UnknownProvider(provider) | Self::AllCoolingDown(provider) => provider,
            Self::Secret { provider, .. } => provider,
        }
    }
}

#[derive(Clone, Default)]
struct ProviderEntry {
    /// Used when no pool is configured.
    reference: Option<SecretRef>,
    pool: Option<Arc<CredentialPool>>,
}

/// Resolves provider credentials per call and feeds outcomes back into the
/// provider's pool.
///
/// Entries are updated through `&self` so an admin write can rebuild a pool
/// without replacing the layer every reader holds.
pub struct CredentialLayer {
    cache: Arc<SecretCache>,
    providers: RwLock<BTreeMap<String, ProviderEntry>>,
}

impl CredentialLayer {
    pub fn new(cache: Arc<SecretCache>) -> Self {
        Self {
            cache,
            providers: RwLock::new(BTreeMap::new()),
        }
    }

    /// Registers or replaces the reference used when no pool is configured.
    pub fn set_provider(&self, provider: impl Into<String>, reference: SecretRef) {
        let mut providers = self
            .providers
            .write()
            .unwrap_or_else(|error| error.into_inner());
        providers.entry(provider.into()).or_default().reference = Some(reference);
    }

    /// Registers or replaces the failover pool for a provider.
    pub fn set_pool(&self, provider: impl Into<String>, pool: Arc<CredentialPool>) {
        let mut providers = self
            .providers
            .write()
            .unwrap_or_else(|error| error.into_inner());
        providers.entry(provider.into()).or_default().pool = Some(pool);
    }

    /// Provider ids with at least one configured credential, in stable order.
    pub fn providers(&self) -> Vec<String> {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|error| error.into_inner());
        providers.keys().cloned().collect()
    }

    /// The pool registered for `provider`, if any.
    pub fn pool(&self, provider: &str) -> Option<Arc<CredentialPool>> {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|error| error.into_inner());
        providers
            .get(provider)
            .and_then(|entry| entry.pool.as_ref())
            .cloned()
    }

    /// Resolves the next usable credential for `provider`.
    ///
    /// The provider lock is released before the cache is awaited, so a slow
    /// resolution never blocks another provider's lookup.
    pub async fn resolve(&self, provider: &str) -> Result<ResolvedCredential, CredentialError> {
        let reference = self.select(provider)?;
        let secret = self
            .cache
            .get_or_resolve(&reference)
            .await
            .map_err(|source| CredentialError::Secret {
                provider: provider.to_string(),
                reference: reference.clone(),
                source,
            })?;
        Ok(ResolvedCredential {
            provider: provider.to_string(),
            reference,
            secret,
        })
    }

    fn select(&self, provider: &str) -> Result<SecretRef, CredentialError> {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|error| error.into_inner());
        let entry = providers
            .get(provider)
            .ok_or_else(|| CredentialError::UnknownProvider(provider.to_string()))?;
        if let Some(pool) = &entry.pool {
            return pool
                .next()
                .cloned()
                .ok_or_else(|| CredentialError::AllCoolingDown(provider.to_string()));
        }
        entry
            .reference
            .clone()
            .ok_or_else(|| CredentialError::UnknownProvider(provider.to_string()))
    }

    /// Maps an HTTP status from a provider call onto a pool report.
    ///
    /// `401` cools the key down as unauthorized and `429` as rate limited;
    /// any other status is not a credential failure and returns `None`.
    pub fn report_http_status(
        &self,
        credential: &ResolvedCredential,
        status: u16,
    ) -> Option<FailureKind> {
        let kind = match status {
            401 => FailureKind::Unauthorized,
            429 => FailureKind::RateLimited,
            _ => return None,
        };
        self.report_failure(credential, kind);
        Some(kind)
    }

    /// Reports a classified failure against the credential's pool.
    pub fn report_failure(&self, credential: &ResolvedCredential, kind: FailureKind) {
        if let Some(pool) = self.pool(credential.provider()) {
            pool.report_failure(credential.reference(), kind);
        }
    }

    /// Clears the credential's cooldown after a successful call.
    pub fn report_success(&self, credential: &ResolvedCredential) {
        if let Some(pool) = self.pool(credential.provider()) {
            pool.report_success(credential.reference());
        }
    }
}

impl fmt::Debug for CredentialLayer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|error| error.into_inner());
        let described = providers
            .iter()
            .map(|(provider, entry)| {
                (
                    provider.clone(),
                    entry.reference.as_ref().map(ToString::to_string),
                    entry.pool.as_ref().map(|pool| pool.keys().len()),
                )
            })
            .collect::<Vec<_>>();
        drop(providers);
        formatter
            .debug_struct("CredentialLayer")
            .field("cache_ttl", &self.cache.ttl())
            .field("providers", &described)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use phoenix_security::secret_source::{MemorySource, SecretSource};

    use super::*;

    /// A [`MemorySource`] that counts how often the cache actually resolves.
    struct CountingSource {
        inner: MemorySource,
        calls: AtomicUsize,
    }

    impl CountingSource {
        fn new(inner: MemorySource) -> Self {
            Self {
                inner,
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl SecretSource for CountingSource {
        async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.inner.resolve(reference).await
        }
    }

    fn cache_with(values: &[(&str, &str)]) -> (Arc<SecretCache>, Arc<CountingSource>) {
        let memory = MemorySource::new();
        for (name, value) in values {
            memory.insert(*name, *value);
        }
        let source = Arc::new(CountingSource::new(memory));
        (Arc::new(SecretCache::new(source.clone())), source)
    }

    #[tokio::test]
    async fn a_cache_hit_resolves_once() {
        let (cache, source) = cache_with(&[("OPENAI_API_KEY", "sk-live-one")]);
        let layer = CredentialLayer::new(cache);
        layer.set_provider("openai", SecretRef::memory("OPENAI_API_KEY"));

        let first = layer.resolve("openai").await.unwrap();
        let second = layer.resolve("openai").await.unwrap();

        assert_eq!(first.secret(), second.secret());
        assert_eq!(first.reference(), &SecretRef::memory("OPENAI_API_KEY"));
        assert_eq!(
            source.calls(),
            1,
            "the second call must come from the cache"
        );
    }

    #[tokio::test]
    async fn a_401_rotates_to_the_next_pooled_key() {
        let (cache, _source) = cache_with(&[("KEY_A", "value-a"), ("KEY_B", "value-b")]);
        let pool = Arc::new(CredentialPool::new(
            "openai",
            vec![SecretRef::memory("KEY_A"), SecretRef::memory("KEY_B")],
        ));
        let layer = CredentialLayer::new(cache);
        layer.set_pool("openai", pool.clone());

        let first = layer.resolve("openai").await.unwrap();
        assert_eq!(first.reference(), &SecretRef::memory("KEY_A"));
        assert_eq!(layer.report_http_status(&first, 500), None);
        assert_eq!(pool.available(), 2, "a server error does not cool a key");

        assert_eq!(
            layer.report_http_status(&first, 401),
            Some(FailureKind::Unauthorized)
        );
        assert!(pool.cooldown_remaining(first.reference()).is_some());

        let second = layer.resolve("openai").await.unwrap();
        assert_eq!(second.reference(), &SecretRef::memory("KEY_B"));
        assert_ne!(first.secret(), second.secret());
    }

    #[tokio::test]
    async fn a_cooling_key_is_skipped_and_all_cooling_is_an_error() {
        let (cache, source) = cache_with(&[("ONLY", "value")]);
        let pool = Arc::new(CredentialPool::new(
            "openai",
            vec![SecretRef::memory("ONLY")],
        ));
        let layer = CredentialLayer::new(cache);
        layer.set_pool("openai", pool.clone());

        let credential = layer.resolve("openai").await.unwrap();
        assert_eq!(
            layer.report_http_status(&credential, 429),
            Some(FailureKind::RateLimited)
        );
        assert!(pool.cooldown_remaining(credential.reference()).is_some());
        assert_eq!(pool.available(), 0);

        let error = layer.resolve("openai").await.unwrap_err();
        assert!(matches!(
            error,
            CredentialError::AllCoolingDown(ref provider) if provider == "openai"
        ));
        assert_eq!(source.calls(), 1, "a cooling key must not be resolved");

        pool.report_success(credential.reference());
        assert!(layer.resolve("openai").await.is_ok());
        assert_eq!(source.calls(), 1, "the recovered key is still cached");
    }

    #[tokio::test]
    async fn debug_output_redacts_the_secret() {
        let (cache, _source) = cache_with(&[("OPENAI_API_KEY", "sk-live-super-secret")]);
        let layer = CredentialLayer::new(cache);
        layer.set_provider("openai", SecretRef::memory("OPENAI_API_KEY"));
        let credential = layer.resolve("openai").await.unwrap();

        let layer_debug = format!("{layer:?}");
        let credential_debug = format!("{credential:?}");
        for rendered in [&layer_debug, &credential_debug] {
            assert!(
                !rendered.contains("sk-live-super-secret"),
                "a secret value must never be printed: {rendered}"
            );
        }
        assert!(layer_debug.contains("OPENAI_API_KEY"));
        assert!(credential_debug.contains("<redacted>"));
        assert_eq!(credential.secret().expose_secret(), "sk-live-super-secret");
    }

    #[tokio::test]
    async fn an_unknown_provider_is_a_typed_error() {
        let (cache, source) = cache_with(&[]);
        let layer = CredentialLayer::new(cache);

        let error = layer.resolve("missing").await.unwrap_err();

        assert!(matches!(
            error,
            CredentialError::UnknownProvider(ref provider) if provider == "missing"
        ));
        assert_eq!(error.provider(), "missing");
        assert_eq!(source.calls(), 0);
    }

    #[tokio::test]
    async fn a_missing_secret_is_reported_with_its_reference() {
        let (cache, _source) = cache_with(&[]);
        let layer = CredentialLayer::new(cache);
        layer.set_provider("openai", SecretRef::memory("MISSING_KEY"));

        let error = layer.resolve("openai").await.unwrap_err();

        assert!(matches!(
            error,
            CredentialError::Secret { ref provider, ref reference, .. }
                if provider == "openai" && reference == &SecretRef::memory("MISSING_KEY")
        ));
        assert!(error.to_string().contains("memory:MISSING_KEY"));
    }
}
