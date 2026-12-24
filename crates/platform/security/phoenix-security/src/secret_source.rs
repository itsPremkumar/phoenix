//! Runtime secret resolution: references, sources and a short-lived cache.
//!
//! [`Secret`] is the value boundary. It deliberately implements neither
//! `Display` nor a value-revealing `Serialize`, its `Debug` output is fixed at
//! `<redacted>`, and equality is constant time. [`SecretRef`] is the loggable
//! handle that names a value without containing it. [`SecretSource`]
//! implementations resolve a reference on demand, and [`SecretCache`] adds a
//! TTL cache with single-flight resolution so a rotated key applies to the
//! next call without a restart.
//!
//! The legacy [`crate::secret::Secret`] remains for configuration parsing
//! compatibility; new runtime code should use this module.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::secret::expand_env_placeholders;

/// Default lifetime of a cached secret: short enough that a rotation applies
/// to the next call, long enough to keep per-call resolution cheap.
pub const DEFAULT_TTL: Duration = Duration::from_secs(30);

/// A source of monotonic time. Injected so tests never sleep.
pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// The wall clock used outside tests.
pub fn system_clock() -> Clock {
    Arc::new(Instant::now)
}

/// A resolved secret value.
///
/// The value can only leave through [`Secret::expose_secret`], which is named
/// so that every dereference is visible in review. The type intentionally has
/// no `Display` implementation, its `Serialize` implementation always fails
/// instead of writing the value, and its `Debug` output is `<redacted>`.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Deliberately explicit: the only way to read the value.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    /// Alias kept for parity with the legacy [`crate::secret::Secret`]
    /// accessor. Prefer [`Secret::expose_secret`] at new call sites.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.expose_secret()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

// Deliberately no `Display` implementation: a secret must never be formatted.

impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        let left = self.0.as_bytes();
        let right = other.0.as_bytes();
        left.len() == right.len() && bool::from(left.ct_eq(right))
    }
}

impl Eq for Secret {}

impl Serialize for Secret {
    fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        Err(serde::ser::Error::custom(
            "secret values cannot be serialized; expose them only at the provider call boundary",
        ))
    }
}

// Deliberately no `Deserialize` implementation either: a secret is produced by
// a `SecretSource`, never parsed from untrusted input.

/// Which kind of source a [`SecretRef`] points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretSourceId {
    Env,
    File,
    Memory,
    Vault,
}

impl SecretSourceId {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Env => "env",
            Self::File => "file",
            Self::Memory => "memory",
            Self::Vault => "vault",
        }
    }
}

impl fmt::Display for SecretSourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A loggable handle to a secret. It names the source and the entry, never the
/// value, so it is safe in events, audit rows and error messages.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SecretRef {
    pub source: SecretSourceId,
    pub name: String,
}

impl SecretRef {
    pub fn new(source: SecretSourceId, name: impl Into<String>) -> Self {
        Self {
            source,
            name: name.into(),
        }
    }

    pub fn env(name: impl Into<String>) -> Self {
        Self::new(SecretSourceId::Env, name)
    }

    pub fn file(path: impl Into<String>) -> Self {
        Self::new(SecretSourceId::File, path)
    }

    pub fn memory(name: impl Into<String>) -> Self {
        Self::new(SecretSourceId::Memory, name)
    }

    pub fn vault(name: impl Into<String>) -> Self {
        Self::new(SecretSourceId::Vault, name)
    }
}

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.source, self.name)
    }
}

/// Errors from secret resolution. Messages carry references (source + name)
/// and paths only, never values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("environment variable `{0}` is not set (or is empty)")]
    MissingEnv(String),
    #[error("cannot read secret file `{path}`: {message}")]
    File { path: String, message: String },
    #[error("secret file `{0}` is empty")]
    EmptyFile(String),
    #[error("the in-memory secret `{0}` is not present")]
    MissingMemory(String),
    #[error("the secret `{0}` resolved to an empty value")]
    EmptyValue(String),
    #[error("the secret reference `{0}` does not match this source")]
    SourceMismatch(String),
    #[error("the secret source `{0}` is not implemented yet")]
    Unsupported(String),
}

/// Resolves a [`SecretRef`] to its value.
#[async_trait]
pub trait SecretSource: Send + Sync {
    async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError>;
}

fn require_source(reference: &SecretRef, expected: SecretSourceId) -> Result<(), SecretError> {
    if reference.source == expected {
        Ok(())
    } else {
        Err(SecretError::SourceMismatch(reference.to_string()))
    }
}

/// Reads `env:<NAME>` from the process environment.
#[derive(Debug, Clone, Copy, Default)]
pub struct EnvSource;

#[async_trait]
impl SecretSource for EnvSource {
    async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
        require_source(reference, SecretSourceId::Env)?;
        match std::env::var(&reference.name) {
            Ok(value) if !value.trim().is_empty() => Ok(Secret::new(value)),
            _ => Err(SecretError::MissingEnv(reference.name.clone())),
        }
    }
}

/// Reads `file:<PATH>` from disk and trims surrounding whitespace.
///
/// `${VAR}` placeholders in the path are expanded, matching
/// [`crate::secret::classify_reference`].
#[derive(Debug, Clone, Copy, Default)]
pub struct FileSource;

#[async_trait]
impl SecretSource for FileSource {
    async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
        require_source(reference, SecretSourceId::File)?;
        let path = expand_env_placeholders(&reference.name);
        let value = tokio::fs::read_to_string(&path)
            .await
            .map_err(|error| SecretError::File {
                path: path.clone(),
                message: error.to_string(),
            })?;
        let value = value.trim();
        if value.is_empty() {
            return Err(SecretError::EmptyFile(path));
        }
        Ok(Secret::new(value))
    }
}

/// In-memory source for tests and dependency injection.
#[derive(Debug, Clone, Default)]
pub struct MemorySource {
    values: Arc<Mutex<HashMap<String, String>>>,
}

impl MemorySource {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, name: impl Into<String>, value: impl Into<String>) {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.into(), value.into());
    }

    pub fn remove(&self, name: &str) {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(name);
    }
}

#[async_trait]
impl SecretSource for MemorySource {
    async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
        require_source(reference, SecretSourceId::Memory)?;
        let values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        match values.get(&reference.name) {
            Some(value) if !value.trim().is_empty() => Ok(Secret::new(value.clone())),
            Some(_) => Err(SecretError::EmptyValue(reference.to_string())),
            None => Err(SecretError::MissingMemory(reference.name.clone())),
        }
    }
}

/// Placeholder for a future Vault-backed source.
#[derive(Debug, Clone, Copy, Default)]
pub struct VaultSource;

#[async_trait]
impl SecretSource for VaultSource {
    async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
        Err(SecretError::Unsupported(reference.to_string()))
    }
}

struct CacheEntry {
    secret: Secret,
    expires_at: Instant,
}

#[derive(Default)]
struct CacheState {
    entries: HashMap<SecretRef, CacheEntry>,
    /// Bumped by every invalidation so an in-flight resolution that started
    /// before an admin write cannot re-insert the rotated-out value.
    generation: u64,
}

/// A TTL cache over any [`SecretSource`] with single-flight resolution.
///
/// Concurrent misses for the same reference resolve once; errors are not
/// cached, so a fixed environment variable or file is picked up on the next
/// call. `invalidate` is the hook for admin writes that rotate a key.
pub struct SecretCache {
    source: Arc<dyn SecretSource>,
    ttl: Duration,
    clock: Clock,
    state: Mutex<CacheState>,
    in_flight: Mutex<HashMap<SecretRef, Arc<tokio::sync::Mutex<()>>>>,
}

impl fmt::Debug for SecretCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretCache")
            .field("ttl", &self.ttl)
            .finish_non_exhaustive()
    }
}

/// Removes its reference from the in-flight map when dropped, so a resolved,
/// failed, or cancelled resolution never leaves an entry behind.
struct InFlightGuard<'a> {
    cache: &'a SecretCache,
    reference: SecretRef,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        let mut in_flight = match self.cache.in_flight.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        in_flight.remove(&self.reference);
    }
}

impl SecretCache {
    pub fn new(source: Arc<dyn SecretSource>) -> Self {
        Self::with_ttl(source, DEFAULT_TTL)
    }

    pub fn with_ttl(source: Arc<dyn SecretSource>, ttl: Duration) -> Self {
        Self::with_clock(source, ttl, system_clock())
    }

    pub fn with_clock(source: Arc<dyn SecretSource>, ttl: Duration, clock: Clock) -> Self {
        Self {
            source,
            ttl,
            clock,
            state: Mutex::new(CacheState::default()),
            in_flight: Mutex::new(HashMap::new()),
        }
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    /// Resolve `reference`, returning a cached value when one is still fresh.
    ///
    /// # Errors
    ///
    /// Returns the source's [`SecretError`] when the secret cannot be resolved;
    /// failures are not cached, so the next call retries the source.
    pub async fn get_or_resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
        if let Some(secret) = self.cached(reference) {
            return Ok(secret);
        }
        let key_lock = {
            let mut in_flight = self
                .in_flight
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Arc::clone(
                in_flight
                    .entry(reference.clone())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        let _guard = key_lock.lock().await;
        let _in_flight = InFlightGuard {
            cache: self,
            reference: reference.clone(),
        };
        if let Some(secret) = self.cached(reference) {
            return Ok(secret);
        }
        let generation = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .generation;
        let secret = self.source.resolve(reference).await?;
        let expires_at = (self.clock)() + self.ttl;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.generation == generation {
            state.entries.insert(
                reference.clone(),
                CacheEntry {
                    secret: secret.clone(),
                    expires_at,
                },
            );
        }
        Ok(secret)
    }

    pub fn invalidate(&self, reference: &SecretRef) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.entries.remove(reference);
        state.generation = state.generation.wrapping_add(1);
        drop(state);
        let mut in_flight = match self.in_flight.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        in_flight.remove(reference);
    }

    pub fn invalidate_all(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.entries.clear();
        state.generation = state.generation.wrapping_add(1);
        drop(state);
        let mut in_flight = match self.in_flight.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        in_flight.clear();
    }

    pub fn len(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entries
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn cached(&self, reference: &SecretRef) -> Option<Secret> {
        let now = (self.clock)();
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .entries
            .get(reference)
            .filter(|entry| entry.expires_at > now)
            .map(|entry| entry.secret.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;

    fn fake_clock() -> (Arc<FakeClock>, Clock) {
        let clock = Arc::new(FakeClock::new());
        let handle: Clock = {
            let clock = Arc::clone(&clock);
            Arc::new(move || clock.now())
        };
        (clock, handle)
    }

    struct FakeClock {
        base: Instant,
        offset_ms: std::sync::atomic::AtomicU64,
    }

    impl FakeClock {
        fn new() -> Self {
            Self {
                base: Instant::now(),
                offset_ms: std::sync::atomic::AtomicU64::new(0),
            }
        }

        fn advance(&self, duration: Duration) {
            self.offset_ms.fetch_add(
                u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
                Ordering::SeqCst,
            );
        }

        fn now(&self) -> Instant {
            self.base + Duration::from_millis(self.offset_ms.load(Ordering::SeqCst))
        }
    }

    #[derive(Default)]
    struct CountingSource {
        calls: AtomicUsize,
    }

    impl CountingSource {
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl SecretSource for CountingSource {
        async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Secret::new(format!("value-for-{}", reference.name)))
        }
    }

    #[derive(Default)]
    struct SlowCountingSource {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl SecretSource for SlowCountingSource {
        async fn resolve(&self, reference: &SecretRef) -> Result<Secret, SecretError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            Ok(Secret::new(format!("value-for-{}", reference.name)))
        }
    }

    #[derive(Default)]
    struct FlakySource {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl SecretSource for FlakySource {
        async fn resolve(&self, _reference: &SecretRef) -> Result<Secret, SecretError> {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(SecretError::MissingEnv("FLAKY".to_string()))
            } else {
                Ok(Secret::new("recovered"))
            }
        }
    }

    // --- redaction boundary ------------------------------------------------

    #[test]
    fn debug_prints_redacted() {
        let secret = Secret::new("sk-live-super-secret-value");
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        assert!(!format!("{secret:?}").contains("super"));
    }

    #[test]
    fn display_is_not_implemented() {
        struct Probe<T>(std::marker::PhantomData<T>);

        trait NoDisplay {
            fn prints(&self) -> bool {
                false
            }
        }

        impl<T> NoDisplay for Probe<T> {}

        impl<T: fmt::Display> Probe<T> {
            fn prints(&self) -> bool {
                // The probe exists to observe that `T: Display` selects this
                // inherent method over the trait default; comparing the phantom
                // keeps the receiver meaningful without needing a `T` value.
                self.0 == std::marker::PhantomData
            }
        }

        // The probe must observe a real `Display` impl, and `Secret` must not
        // have one.
        assert!(Probe::<String>(std::marker::PhantomData).prints());
        assert!(!Probe::<Secret>(std::marker::PhantomData).prints());
    }

    #[test]
    fn serialization_is_refused() {
        let error = serde_json::to_string(&Secret::new("sk-live-super-secret-value")).unwrap_err();
        assert!(error.to_string().contains("cannot be serialized"));
        assert!(!error.to_string().contains("super"));
    }

    #[test]
    fn equality_is_value_based() {
        assert_eq!(Secret::new("token-abc"), Secret::new("token-abc"));
        assert_ne!(Secret::new("token-abc"), Secret::new("token-abd"));
        assert_ne!(Secret::new("token-abc"), Secret::new("token-abc-longer"));
    }

    #[test]
    fn error_messages_never_embed_a_value() {
        let cases = [
            SecretError::MissingEnv("OPENAI_API_KEY".to_string()),
            SecretError::File {
                path: "C:/keys/openai".to_string(),
                message: "access denied".to_string(),
            },
            SecretError::EmptyFile("C:/keys/openai".to_string()),
            SecretError::MissingMemory("MEM_KEY".to_string()),
            SecretError::EmptyValue("memory:MEM_KEY".to_string()),
            SecretError::SourceMismatch("env:OPENAI_API_KEY".to_string()),
            SecretError::Unsupported("vault:secret/data/openai".to_string()),
        ];
        for error in cases {
            let rendered = error.to_string();
            assert!(!rendered.contains("sk-live"), "{rendered}");
            assert!(!rendered.is_empty(), "the error rendered nothing");
        }
    }

    #[test]
    fn reference_display_is_safe_to_log() {
        assert_eq!(
            SecretRef::env("OPENAI_API_KEY").to_string(),
            "env:OPENAI_API_KEY"
        );
        assert_eq!(
            SecretRef::file("C:/keys/openai").to_string(),
            "file:C:/keys/openai"
        );
        assert_eq!(
            SecretRef::vault("secret/data/openai").to_string(),
            "vault:secret/data/openai"
        );
    }

    #[test]
    fn reference_round_trips_through_serde() {
        let reference = SecretRef::env("OPENAI_API_KEY");
        let json = serde_json::to_string(&reference).unwrap();
        assert_eq!(json, r#"{"source":"env","name":"OPENAI_API_KEY"}"#);
        assert_eq!(serde_json::from_str::<SecretRef>(&json).unwrap(), reference);
    }

    // --- sources -----------------------------------------------------------

    #[tokio::test]
    async fn env_source_reads_the_environment() {
        let name = "PHOENIX_TEST_SECRET_SOURCE_ENV_VALUE";
        std::env::set_var(name, "env-value");
        let secret = EnvSource.resolve(&SecretRef::env(name)).await.unwrap();
        std::env::remove_var(name);
        assert_eq!(secret.expose_secret(), "env-value");
    }

    #[tokio::test]
    async fn env_source_rejects_a_missing_or_empty_variable() {
        let name = "PHOENIX_TEST_SECRET_SOURCE_ENV_MISSING";
        std::env::remove_var(name);
        let error = EnvSource.resolve(&SecretRef::env(name)).await.unwrap_err();
        assert_eq!(error, SecretError::MissingEnv(name.to_string()));

        std::env::set_var(name, "   ");
        let error = EnvSource.resolve(&SecretRef::env(name)).await.unwrap_err();
        std::env::remove_var(name);
        assert_eq!(error, SecretError::MissingEnv(name.to_string()));
    }

    #[tokio::test]
    async fn sources_reject_a_reference_they_do_not_own() {
        let error = EnvSource
            .resolve(&SecretRef::file("C:/keys/openai"))
            .await
            .unwrap_err();
        assert_eq!(
            error,
            SecretError::SourceMismatch("file:C:/keys/openai".to_string())
        );
    }

    #[tokio::test]
    async fn file_source_trims_the_file_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key.txt");
        std::fs::write(&path, "  file-value\n").unwrap();
        let secret = FileSource
            .resolve(&SecretRef::file(path.display().to_string()))
            .await
            .unwrap();
        assert_eq!(secret.expose_secret(), "file-value");
    }

    #[tokio::test]
    async fn file_source_reports_empty_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty.txt");
        std::fs::write(&empty, " \n\t ").unwrap();
        let error = FileSource
            .resolve(&SecretRef::file(empty.display().to_string()))
            .await
            .unwrap_err();
        assert!(matches!(error, SecretError::EmptyFile(_)));

        let missing = dir.path().join("missing.txt");
        let error = FileSource
            .resolve(&SecretRef::file(missing.display().to_string()))
            .await
            .unwrap_err();
        assert!(matches!(error, SecretError::File { .. }));
        assert!(!error.to_string().contains("file-value"));
    }

    #[tokio::test]
    async fn memory_source_serves_injected_values() {
        let source = MemorySource::new();
        source.insert("MEM_KEY", "memory-value");
        let secret = source.resolve(&SecretRef::memory("MEM_KEY")).await.unwrap();
        assert_eq!(secret.expose_secret(), "memory-value");

        source.remove("MEM_KEY");
        let error = source
            .resolve(&SecretRef::memory("MEM_KEY"))
            .await
            .unwrap_err();
        assert_eq!(error, SecretError::MissingMemory("MEM_KEY".to_string()));
    }

    #[tokio::test]
    async fn memory_source_reports_empty_values() {
        let source = MemorySource::new();
        source.insert("EMPTY_KEY", "   ");
        let error = source
            .resolve(&SecretRef::memory("EMPTY_KEY"))
            .await
            .unwrap_err();
        assert_eq!(
            error,
            SecretError::EmptyValue("memory:EMPTY_KEY".to_string())
        );
    }

    #[tokio::test]
    async fn vault_is_an_explicit_future_stub() {
        let error = VaultSource
            .resolve(&SecretRef::vault("secret/data/openai"))
            .await
            .unwrap_err();
        assert!(matches!(error, SecretError::Unsupported(_)));
        assert!(error.to_string().contains("not implemented"));
    }

    // --- cache -------------------------------------------------------------

    #[tokio::test]
    async fn cache_reuses_a_value_until_the_ttl_expires() {
        let source = Arc::new(CountingSource::default());
        let (clock, clock_handle) = fake_clock();
        let cache = SecretCache::with_clock(source.clone(), Duration::from_secs(30), clock_handle);
        let reference = SecretRef::env("CACHE_KEY");

        cache.get_or_resolve(&reference).await.unwrap();
        clock.advance(Duration::from_secs(29));
        cache.get_or_resolve(&reference).await.unwrap();
        assert_eq!(source.calls(), 1);

        clock.advance(Duration::from_secs(2));
        cache.get_or_resolve(&reference).await.unwrap();
        assert_eq!(source.calls(), 2);
    }

    #[tokio::test]
    async fn invalidate_drops_only_the_named_reference() {
        let source = Arc::new(CountingSource::default());
        let cache = SecretCache::new(source.clone());
        let first = SecretRef::env("FIRST");
        let second = SecretRef::env("SECOND");

        cache.get_or_resolve(&first).await.unwrap();
        cache.get_or_resolve(&second).await.unwrap();
        assert_eq!(source.calls(), 2);

        cache.invalidate(&first);
        cache.get_or_resolve(&first).await.unwrap();
        cache.get_or_resolve(&second).await.unwrap();
        assert_eq!(source.calls(), 3);

        cache.invalidate_all();
        assert!(cache.is_empty());
        cache.get_or_resolve(&first).await.unwrap();
        cache.get_or_resolve(&second).await.unwrap();
        assert_eq!(source.calls(), 5);
    }

    #[tokio::test]
    async fn concurrent_misses_resolve_once() {
        let source = Arc::new(SlowCountingSource::default());
        let cache = SecretCache::new(source.clone());
        let reference = SecretRef::env("SINGLE_FLIGHT");

        let (first, second) = tokio::join!(
            cache.get_or_resolve(&reference),
            cache.get_or_resolve(&reference)
        );
        assert_eq!(
            first.unwrap().expose_secret(),
            second.unwrap().expose_secret()
        );
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn invalidation_during_resolution_is_not_cached() {
        let source = Arc::new(SlowCountingSource::default());
        let cache = Arc::new(SecretCache::new(source.clone()));
        let reference = SecretRef::env("ROTATED");

        let resolving = {
            let cache = Arc::clone(&cache);
            let reference = reference.clone();
            tokio::spawn(async move { cache.get_or_resolve(&reference).await.unwrap() })
        };
        // Let the resolver reach its yield point, then rotate the key.
        tokio::task::yield_now().await;
        cache.invalidate(&reference);
        resolving.await.unwrap();

        assert!(cache.is_empty());
        cache.get_or_resolve(&reference).await.unwrap();
        assert_eq!(source.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn errors_are_not_cached() {
        let source = Arc::new(FlakySource::default());
        let cache = SecretCache::new(source.clone());
        let reference = SecretRef::env("FLAKY");

        assert!(cache.get_or_resolve(&reference).await.is_err());
        let secret = cache.get_or_resolve(&reference).await.unwrap();
        assert_eq!(secret.expose_secret(), "recovered");
        assert_eq!(source.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn in_flight_entries_are_removed_after_resolution() {
        let source = Arc::new(CountingSource::default());
        let cache = SecretCache::new(source.clone());
        let reference = SecretRef::env("IN_FLIGHT");

        cache.get_or_resolve(&reference).await.unwrap();

        assert!(
            cache.in_flight.lock().unwrap().is_empty(),
            "a finished resolution must not leave an in-flight entry behind"
        );
    }

    #[tokio::test]
    async fn in_flight_entries_are_removed_after_a_failed_resolution() {
        let source = Arc::new(FlakySource::default());
        let cache = SecretCache::new(source.clone());
        let reference = SecretRef::env("IN_FLIGHT_FAILED");

        assert!(cache.get_or_resolve(&reference).await.is_err());

        assert!(
            cache.in_flight.lock().unwrap().is_empty(),
            "a failed resolution must not leave an in-flight entry behind"
        );
    }

    #[tokio::test]
    async fn invalidation_clears_the_in_flight_entry() {
        let source = Arc::new(SlowCountingSource::default());
        let cache = Arc::new(SecretCache::new(source.clone()));
        let reference = SecretRef::env("IN_FLIGHT_ROTATED");

        let resolving = {
            let cache = Arc::clone(&cache);
            let reference = reference.clone();
            tokio::spawn(async move { cache.get_or_resolve(&reference).await.unwrap() })
        };
        tokio::task::yield_now().await;
        assert_eq!(cache.in_flight.lock().unwrap().len(), 1);

        cache.invalidate(&reference);
        assert!(cache.in_flight.lock().unwrap().is_empty());

        cache.invalidate_all();
        assert!(cache.in_flight.lock().unwrap().is_empty());

        resolving.await.unwrap();
        assert!(cache.in_flight.lock().unwrap().is_empty());
    }

    #[test]
    fn default_ttl_is_thirty_seconds() {
        assert_eq!(DEFAULT_TTL, Duration::from_secs(30));
    }
}
