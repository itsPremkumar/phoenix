//! Bounded read → hash → parse → validate → resolve pipeline for the editable
//! model configuration. Additive: not wired into `Config::load`.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use phoenix_model_config::resolve::ResolvedCatalog;
use phoenix_model_config::schema::{ModelsConfig, OperatorConfig, ProvidersConfig};
use phoenix_model_config::validate::validate_all;
use thiserror::Error;

use super::locator::{unix_millis, LocatorError, SourceSet, SourceStamp};

/// Hard cap on each individual config file. 16 MiB is an explicit value with
/// >2x headroom over the tracked authorities named in audit 01
/// > (`config/models.toml` ~4.35 MB and `config/generated/model-catalog.json`
/// > ~6.5 MB). Reads at or below the cap are admitted; larger files remain
/// > fail-closed via `LoadError::TooLarge`. The watcher shares this constant.
pub const MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("model config discovery failed: {0}")]
    Locator(#[from] LocatorError),
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not valid UTF-8: {source}")]
    Utf8 {
        path: PathBuf,
        #[source]
        source: std::str::Utf8Error,
    },
    #[error("{path} exceeds the config size cap of {} bytes", MAX_CONFIG_BYTES)]
    TooLarge { path: PathBuf },
    #[error("cannot parse {path} as TOML: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error("model config validation failed: {0:?}")]
    Validation(Vec<String>),
}

/// Lower-case hex SHA-256 of `bytes`, for provenance and the watcher's hash
/// gate.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in &digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

struct LoadedFile {
    path: PathBuf,
    bytes: Vec<u8>,
    stamp: SourceStamp,
}

fn read_source(path: &Path) -> Result<LoadedFile, LoadError> {
    let metadata = fs_metadata(path)?;
    let len = metadata.len();
    if len > MAX_CONFIG_BYTES {
        return Err(LoadError::TooLarge {
            path: path.to_path_buf(),
        });
    }
    let file = File::open(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let capacity = usize::try_from(len).map_err(|_| LoadError::TooLarge {
        path: path.to_path_buf(),
    })?;
    let mut bytes = Vec::with_capacity(capacity);
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| LoadError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_CONFIG_BYTES {
        return Err(LoadError::TooLarge {
            path: path.to_path_buf(),
        });
    }
    let len = u64::try_from(bytes.len()).map_err(|_| LoadError::TooLarge {
        path: path.to_path_buf(),
    })?;
    let sha256 = sha256_hex(&bytes);
    Ok(LoadedFile {
        path: path.to_path_buf(),
        bytes,
        stamp: SourceStamp {
            len,
            mtime_ms: unix_millis(metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH)),
            sha256,
        },
    })
}

// Alias keeps the `LoadedFile` literal readable and the metadata call isolated.
fn fs_metadata(path: &Path) -> Result<std::fs::Metadata, LoadError> {
    std::fs::metadata(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Immutable runtime snapshot. `Arc`s are cloned cheaply by `snapshot()`.
#[derive(Debug, Clone)]
pub struct ModelConfig {
    pub version: u32,
    pub catalog: Arc<ResolvedCatalog>,
    pub operator: Arc<OperatorConfig>,
    pub provenance: SourceSet,
    pub generation: u64,
}

impl ModelConfig {
    /// Empty placeholder snapshot: installed before the authority loads and
    /// kept when it cannot be loaded. No model facts are encoded here.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            version: 0,
            catalog: Arc::new(ResolvedCatalog::new()),
            operator: Arc::new(OperatorConfig::default()),
            provenance: SourceSet::default(),
            generation: 0,
        }
    }
}

/// Outcome of a load or reload attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Applied {
        generation: u64,
    },
    Rejected {
        issues: Vec<String>,
        kept_generation: u64,
    },
    NoConfig {
        reason: String,
    },
}

impl LoadStatus {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Applied { .. } => "applied",
            Self::Rejected { .. } => "rejected",
            Self::NoConfig { .. } => "no_config",
        }
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        match self {
            Self::Applied { generation }
            | Self::Rejected {
                kept_generation: generation,
                ..
            } => *generation,
            Self::NoConfig { .. } => 0,
        }
    }

    #[must_use]
    pub fn is_applied(&self) -> bool {
        matches!(self, Self::Applied { .. })
    }
}

/// What a reload attempt did, when it started and how long it took.
#[derive(Debug, Clone)]
pub struct ReloadReport {
    pub status: LoadStatus,
    pub generation: u64,
    pub changed_paths: Vec<PathBuf>,
    pub started_at: SystemTime,
    pub elapsed: Duration,
}

impl ReloadReport {
    #[must_use]
    pub fn new(status: LoadStatus, changed_paths: Vec<PathBuf>, started_at: SystemTime) -> Self {
        let generation = status.generation();
        Self {
            status,
            generation,
            changed_paths,
            started_at,
            elapsed: started_at.elapsed().unwrap_or_default(),
        }
    }
}

/// Cache key for the authority snapshot: each source path with its
/// `(len, mtime_ms)` metadata stamp. A hit means no file was re-read,
/// re-parsed, re-validated, or re-resolved.
type SnapshotKey = Vec<(PathBuf, u64, u64)>;

/// One-entry memo for the generation-1 snapshot. The lock is held only to
/// look up or store the finished snapshot, never during parsing, so
/// concurrent first loads may both build (benign: identical inputs,
/// last store wins).
struct SnapshotCache<T> {
    inner: std::sync::Mutex<Option<(SnapshotKey, T)>>,
}

impl<T> SnapshotCache<T> {
    const fn new() -> Self {
        Self {
            inner: std::sync::Mutex::new(None),
        }
    }

    fn get_or_build(
        &self,
        key: SnapshotKey,
        build: impl FnOnce() -> Result<T, LoadError>,
    ) -> Result<T, LoadError>
    where
        T: Clone,
    {
        if let Some((cached_key, value)) = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            if *cached_key == key {
                return Ok(value.clone());
            }
        }
        let value = build()?;
        *self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((key, value.clone()));
        Ok(value)
    }
}

static SNAPSHOT_CACHE: SnapshotCache<ModelConfig> = SnapshotCache::new();

fn snapshot_key(sources: &SourceSet) -> Option<SnapshotKey> {
    let mut key = Vec::with_capacity(3);
    for path in [&sources.models, &sources.providers, &sources.operator] {
        let metadata = std::fs::metadata(path).ok()?;
        let mtime_ms = unix_millis(metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        key.push((path.clone(), metadata.len(), mtime_ms));
    }
    Some(key)
}

/// Discover sources and build a fresh snapshot (generation 1).
///
/// R1.5: repeated calls (every `Config::load` path reaches this via
/// `apply_authority`) reuse the cached snapshot while all three source
/// stamps are unchanged. `ModelConfig` clones are cheap (the catalog and
/// operator tiers are `Arc`s). Explicit reloads through `load_from` bypass
/// the cache entirely, so generation/reload semantics are untouched.
///
/// # Errors
///
/// Returns [`LoadError`] when discovery, reading, parsing or validation of the
/// model configuration sources fails.
pub fn load() -> Result<ModelConfig, LoadError> {
    let sources = super::locator::discover()?;
    match snapshot_key(&sources) {
        Some(key) => SNAPSHOT_CACHE.get_or_build(key, || load_from(&sources, 1)),
        None => load_from(&sources, 1),
    }
}

/// Build a snapshot from an already-discovered source set. Parsing happens
/// entirely off any service lock; the caller performs the final atomic swap.
///
/// # Errors
///
/// Returns [`LoadError`] when a source cannot be read, is not valid UTF-8, or
/// fails parsing or validation.
pub fn load_from(sources: &SourceSet, generation: u64) -> Result<ModelConfig, LoadError> {
    let read_started = Instant::now();
    let models_file = read_source(&sources.models)?;
    let providers_file = read_source(&sources.providers)?;
    let operator_file = read_source(&sources.operator)?;
    let read_ms = u64::try_from(read_started.elapsed().as_millis()).unwrap_or(u64::MAX);

    let models_text =
        std::str::from_utf8(&models_file.bytes).map_err(|source| LoadError::Utf8 {
            path: models_file.path.clone(),
            source,
        })?;
    let providers_text =
        std::str::from_utf8(&providers_file.bytes).map_err(|source| LoadError::Utf8 {
            path: providers_file.path.clone(),
            source,
        })?;
    let operator_text =
        std::str::from_utf8(&operator_file.bytes).map_err(|source| LoadError::Utf8 {
            path: operator_file.path.clone(),
            source,
        })?;

    let parse_started = Instant::now();
    let models: ModelsConfig = toml::from_str(models_text).map_err(|source| LoadError::Parse {
        path: models_file.path.clone(),
        source,
    })?;
    let providers: ProvidersConfig =
        toml::from_str(providers_text).map_err(|source| LoadError::Parse {
            path: providers_file.path.clone(),
            source,
        })?;
    let operator: OperatorConfig =
        toml::from_str(operator_text).map_err(|source| LoadError::Parse {
            path: operator_file.path.clone(),
            source,
        })?;
    let parse_ms = u64::try_from(parse_started.elapsed().as_millis()).unwrap_or(u64::MAX);

    let validate_started = Instant::now();
    let issues = validate_all(&models, &providers, &operator);
    let validate_ms = u64::try_from(validate_started.elapsed().as_millis()).unwrap_or(u64::MAX);
    if !issues.is_empty() {
        return Err(LoadError::Validation(
            issues.into_iter().map(|issue| issue.to_string()).collect(),
        ));
    }

    let resolve_started = Instant::now();
    // `validate_all` above is exactly the gate `ResolvedCatalog::try_from`
    // would re-run on the same immutable inputs, so building from the
    // validated configs cannot fail (same pattern as `resolve_layers`).
    let catalog = ResolvedCatalog::from_configs(&models, &providers);
    let resolve_ms = u64::try_from(resolve_started.elapsed().as_millis()).unwrap_or(u64::MAX);

    tracing::debug!(
        read_ms,
        parse_ms,
        validate_ms,
        resolve_ms,
        "model catalog load stages"
    );

    let mut provenance = sources.clone();
    provenance
        .provenance
        .insert(models_file.path, models_file.stamp);
    provenance
        .provenance
        .insert(providers_file.path, providers_file.stamp);
    provenance
        .provenance
        .insert(operator_file.path, operator_file.stamp);

    Ok(ModelConfig {
        version: models.schema_version,
        catalog: Arc::new(catalog),
        operator: Arc::new(operator),
        provenance,
        generation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_cache_reuses_the_build_until_the_key_changes() {
        use std::cell::Cell;

        let cache = SnapshotCache::<u32>::new();
        let builds = Cell::new(0u32);
        let key = |len: u64| vec![(PathBuf::from("models.toml"), len, 1_700_000_000_000)];

        let first = cache
            .get_or_build(key(10), || {
                builds.set(builds.get() + 1);
                Ok(42)
            })
            .expect("first build");
        let second = cache
            .get_or_build(key(10), || {
                builds.set(builds.get() + 1);
                Ok(7)
            })
            .expect("cached build");
        assert_eq!(first, 42);
        assert_eq!(second, 42, "an unchanged stamp must not rebuild");
        assert_eq!(builds.get(), 1);

        let third = cache
            .get_or_build(key(11), || {
                builds.set(builds.get() + 1);
                Ok(7)
            })
            .expect("rebuilt after stamp change");
        assert_eq!(third, 7);
        assert_eq!(builds.get(), 2);

        // A failed build is never cached: the next call retries.
        let failed = cache.get_or_build(key(12), || {
            Err(LoadError::TooLarge {
                path: PathBuf::new(),
            })
        });
        assert!(failed.is_err());
        let retried = cache
            .get_or_build(key(12), || {
                builds.set(builds.get() + 1);
                Ok(9)
            })
            .expect("retry after failure");
        assert_eq!(retried, 9);
        assert_eq!(builds.get(), 3);
    }

    #[test]
    fn sha256_is_stable_and_hex_encoded() {
        let first = sha256_hex(b"schema_version = 1\n");
        let second = sha256_hex(b"schema_version = 1\n");
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, sha256_hex(b"schema_version = 2\n"));
    }

    #[test]
    fn over_cap_read_is_rejected_without_loading_the_file() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let path = temp.path().join("huge.toml");
        let file = File::create(&path).expect("create file");
        file.set_len(MAX_CONFIG_BYTES + 1).expect("extend file");
        assert!(matches!(
            read_source(&path),
            Err(LoadError::TooLarge { .. })
        ));
    }

    /// Audit 01 regression: the tracked authority is ~4.35 MB, which the old
    /// 1 MiB bounded read rejected before any parsing could happen. The
    /// loader's read path must admit the real file.
    #[test]
    fn tracked_models_authority_is_admitted_by_bounded_read() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config/models.toml");
        let on_disk_len = std::fs::metadata(&path)
            .unwrap_or_else(|error| panic!("cannot stat {}: {error}", path.display()))
            .len();
        assert!(
            on_disk_len > 1024 * 1024,
            "precondition: authority must exceed the old 1 MiB cap"
        );

        let loaded = read_source(&path)
            .unwrap_or_else(|error| panic!("bounded read rejected {}: {error}", path.display()));
        assert_eq!(u64::try_from(loaded.bytes.len()).unwrap(), on_disk_len);
        assert_eq!(loaded.stamp.len, on_disk_len);
        assert_eq!(loaded.stamp.sha256, sha256_hex(&loaded.bytes));
    }

    #[test]
    fn typed_parser_accepts_tracked_models_authority_capability_mappings() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config/models.toml");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let models: ModelsConfig = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("typed parser rejected {}: {error}", path.display()));

        assert_eq!(models.schema_version, 1);
        // The tracked authority is the source of truth for this count; it
        // grows when the catalog does (9,049 as of 2026-12-12, after the
        // free-lane additions — keep in step with
        // config/spec/model-config-invariants.json counts).
        assert_eq!(models.models.len(), 9_049);
        let first = models
            .models
            .first()
            .expect("tracked model catalog is non-empty");
        assert_eq!(
            first.capabilities.text_input,
            phoenix_model_config::schema::CapabilityLevel::Supported
        );
        assert_eq!(
            first.capabilities.tool_calling,
            phoenix_model_config::schema::CapabilityLevel::Supported
        );
        let issues = phoenix_model_config::validate::validate_models(&models);
        assert!(
            issues.is_empty(),
            "tracked model authority must pass the typed model validator: {issues:?}"
        );
    }

    /// The cap must leave documented headroom over both on-disk authorities
    /// named in audit 01, not merely equal the larger one.
    #[test]
    fn size_cap_has_headroom_over_tracked_authorities() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        for (relative, label) in [
            ("../../../config/models.toml", "models.toml"),
            (
                "../../../config/generated/model-catalog.json",
                "model-catalog.json",
            ),
        ] {
            let path = root.join(relative);
            let len = std::fs::metadata(&path)
                .unwrap_or_else(|error| panic!("cannot stat {}: {error}", path.display()))
                .len();
            assert!(
                MAX_CONFIG_BYTES >= len.saturating_mul(2),
                "cap {MAX_CONFIG_BYTES} must leave >=2x headroom over {label} ({len} bytes)"
            );
        }
    }

    /// Boundary invariant: exactly at the cap is admitted; one byte above is
    /// still rejected by `over_cap_read_is_rejected_without_loading_the_file`.
    #[test]
    fn payload_exactly_at_cap_is_admitted() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let path = temp.path().join("at-cap.toml");
        let file = File::create(&path).expect("create file");
        file.set_len(MAX_CONFIG_BYTES).expect("extend file");
        let loaded = read_source(&path).expect("payload at the cap must be admitted");
        assert_eq!(loaded.stamp.len, MAX_CONFIG_BYTES);
    }

    /// Audit 01 regression (real TOML path): a minimal authority-shaped
    /// fixture with `extra_env` and `[shared_env]` must parse through the
    /// typed `ProvidersConfig` parser used by `load_from`.
    const AUTHORITY_SHAPED_TOML: &str = r#"
schema_version = 1

[[providers]]
id = "cloudflare-workers-ai"
display_name = "Cloudflare Workers AI"
api = "openai-compatible"
wire_protocol = "openai_compatible"
base_url = "https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID}/ai/v1"
api_key_env = "CLOUDFLARE_API_KEY"
auth_type = "api_key"
aliases = []
extra_env = ["CLOUDFLARE_ACCOUNT_ID"]
enabled = true

[shared_env]
CLOUDFLARE_API_KEY = ["cloudflare-ai-gateway", "cloudflare-workers-ai"]
"#;

    #[test]
    fn typed_providers_config_parses_authority_extra_env_and_shared_env() {
        let providers: ProvidersConfig = toml::from_str(AUTHORITY_SHAPED_TOML)
            .expect("authority-shaped TOML must parse through the typed parser");
        assert_eq!(
            providers.providers[0].extra_env,
            vec!["CLOUDFLARE_ACCOUNT_ID"]
        );
        assert_eq!(
            providers.shared_env["CLOUDFLARE_API_KEY"],
            vec!["cloudflare-ai-gateway", "cloudflare-workers-ai"]
        );
        let value = serde_json::to_value(&providers).unwrap();
        assert_eq!(
            value["providers"][0]["extra_env"][0],
            "CLOUDFLARE_ACCOUNT_ID"
        );
        assert_eq!(
            value["shared_env"]["CLOUDFLARE_API_KEY"][1],
            "cloudflare-workers-ai"
        );
    }

    /// End-to-end proof of the audit 01 claim: the real tracked authority must
    /// be accepted by the same typed `ProvidersConfig` parser `load_from` uses.
    #[test]
    fn typed_parser_accepts_the_tracked_provider_authority() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config/providers.toml");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let providers: ProvidersConfig = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("typed parser rejected {}: {error}", path.display()));

        assert_eq!(providers.schema_version, 1);
        assert!(providers.providers.iter().any(|provider| {
            provider.id == "cloudflare-workers-ai"
                && provider.extra_env == ["CLOUDFLARE_ACCOUNT_ID"]
        }));
        assert_eq!(
            providers.shared_env["CLOUDFLARE_API_KEY"],
            ["cloudflare-ai-gateway", "cloudflare-workers-ai"]
        );
    }
}
