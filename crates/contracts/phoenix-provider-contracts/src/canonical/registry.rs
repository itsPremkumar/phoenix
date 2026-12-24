use super::CanonicalModel;
use anyhow::{bail, Context, Result};
use futures::StreamExt;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::{RwLock, RwLockReadGuard};
use std::time::Duration;

const MAX_CATALOG_BYTES: usize = 32 * 1024 * 1024;
const CATALOG_FILENAME: &str = "models_dev_api.json";
const ETAG_FILENAME: &str = "models_dev_api.etag";

/// Generated, hash-verified catalog cache (runtime authority).
pub const GENERATED_CATALOG_FILE: &str = "config/generated/model-catalog.json";

/// Authoritative path override shared with the model-catalog reader.
pub const GENERATED_CATALOG_FILE_ENV: &str = "PHOENIX_MODEL_CATALOG_FILE";

/// Locates the generated catalog: env override first, then the repo-relative
/// path under the current directory / executable ancestors.
#[must_use]
pub fn runtime_catalog_path() -> Option<PathBuf> {
    if let Some(override_path) =
        std::env::var_os(GENERATED_CATALOG_FILE_ENV).filter(|value| !value.is_empty())
    {
        return Some(PathBuf::from(override_path));
    }
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.extend(parent.ancestors().map(Path::to_path_buf));
        }
    }
    roots
        .into_iter()
        .map(|root| root.join(GENERATED_CATALOG_FILE))
        .find(|candidate| candidate.is_file())
}

/// Runtime-only registry. There is no compile-time catalog: the process starts
/// empty and [`activate_default`] (called automatically by [`bundled`] on the
/// first read) installs the generated `model-catalog.json` when it exists.
/// Reads that happen before activation, or when the file is absent, get a
/// descriptive `Err` instead of a stale embedded snapshot.
static ACTIVE_REGISTRY: LazyLock<RwLock<Result<CanonicalModelRegistry>>> = LazyLock::new(|| {
    RwLock::new(Err(anyhow::anyhow!(
        "no runtime model catalog installed; call `canonical::activate_default()` or place \
         config/generated/model-catalog.json on disk"
    )))
});

/// One-time default activation. The generated JSON path is automatic for every
/// reader of [`CanonicalModelRegistry::bundled`] so callers need no startup
/// hook; an explicit `PHOENIX_MODEL_CONFIG_V2=off` keeps the legacy opt-out.
static DEFAULT_ACTIVATION: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn v2_enabled() -> bool {
    !std::env::var("PHOENIX_MODEL_CONFIG_V2")
        .is_ok_and(|value| value.trim().eq_ignore_ascii_case("off"))
}

#[derive(Debug)]
pub struct CanonicalModelRegistryGuard(RwLockReadGuard<'static, Result<CanonicalModelRegistry>>);

impl Deref for CanonicalModelRegistryGuard {
    type Target = CanonicalModelRegistry;

    fn deref(&self) -> &Self::Target {
        // `bundled()` only hands out this guard after validating the `Ok`
        // registry, and activation never stores an `Err`, so the empty
        // fallback below is unreachable; it keeps the deref total without a
        // panic in the guard's hot path.
        static EMPTY: LazyLock<CanonicalModelRegistry> = LazyLock::new(CanonicalModelRegistry::new);
        match self.0.as_ref() {
            Ok(registry) => registry,
            Err(_) => &EMPTY,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CanonicalModelRegistry {
    models: HashMap<(String, String), CanonicalModel>,
}

impl CanonicalModelRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            models: HashMap::new(),
        }
    }

    /// Returns the active canonical model registry.
    ///
    /// # Errors
    ///
    /// Returns an error when the registry lock is poisoned or no runtime
    /// catalog has been installed.
    pub fn bundled() -> Result<CanonicalModelRegistryGuard> {
        // Automatic startup hook: install the generated catalog before the
        // first read. `OnceLock` keeps this to one attempt per process and a
        // rejected/invalid file leaves the last-good registry untouched.
        DEFAULT_ACTIVATION.get_or_init(|| v2_enabled() && activate_default());
        let guard = ACTIVE_REGISTRY
            .read()
            .map_err(|_| anyhow::anyhow!("canonical model registry lock poisoned"))?;
        if let Err(error) = &*guard {
            anyhow::bail!("{error}");
        }
        Ok(CanonicalModelRegistryGuard(guard))
    }

    /// Parses a registry from canonical model JSON.
    ///
    /// # Errors
    ///
    /// Returns an error when the JSON is invalid or empty, when a model id is
    /// duplicated or lacks a `provider/model` form.
    pub fn from_json(content: &str) -> Result<Self> {
        let models: Vec<CanonicalModel> =
            serde_json::from_str(content).context("Failed to parse canonical models JSON")?;
        if models.is_empty() {
            bail!("canonical model catalog is empty");
        }

        let mut seen = HashSet::new();
        let mut registry = Self::new();
        for model in models {
            if !seen.insert(model.id.clone()) {
                bail!("duplicate canonical model id: {}", model.id);
            }
            let (provider, model_name) = model
                .id
                .split_once('/')
                .with_context(|| format!("invalid canonical model id: {}", model.id))?;
            registry.register(provider, model_name, model.clone());
        }
        Ok(registry)
    }

    /// Reads a registry from a canonical model JSON file.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read or [`Self::from_json`]
    /// rejects its content.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let content = std::fs::read_to_string(path.as_ref())
            .context("Failed to read canonical models file")?;
        Self::from_json(&content)
    }

    /// Writes every model as sorted, pretty-printed JSON.
    ///
    /// # Errors
    ///
    /// Returns an error when serialization or the file write fails.
    pub fn to_file(&self, path: impl AsRef<Path>) -> Result<()> {
        let mut models: Vec<&CanonicalModel> = self.models.values().collect();
        models.sort_by(|a, b| a.id.cmp(&b.id));
        let json = serde_json::to_string_pretty(&models)
            .context("Failed to serialize canonical models")?;
        std::fs::write(path.as_ref(), json).context("Failed to write canonical models file")?;
        Ok(())
    }

    pub fn register(&mut self, provider: &str, model: &str, canonical_model: CanonicalModel) {
        self.models
            .insert((provider.to_string(), model.to_string()), canonical_model);
    }

    #[must_use]
    pub fn get(&self, provider: &str, model: &str) -> Option<&CanonicalModel> {
        self.models.get(&(provider.to_string(), model.to_string()))
    }

    #[must_use]
    pub fn get_all_models_for_provider(&self, provider: &str) -> Vec<CanonicalModel> {
        self.models
            .iter()
            .filter(|((p, _), _)| p == provider)
            .map(|(_, model)| model.clone())
            .collect()
    }

    #[must_use]
    pub fn all_models(&self) -> Vec<&CanonicalModel> {
        self.models.values().collect()
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.models.len()
    }
}

impl Default for CanonicalModelRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn activate(registry: CanonicalModelRegistry) -> Result<()> {
    *ACTIVE_REGISTRY
        .write()
        .map_err(|_| anyhow::anyhow!("canonical model registry lock poisoned"))? = Ok(registry);
    Ok(())
}

/// Installs a registry derived from a **runtime** catalog snapshot into the
/// existing [`ACTIVE_REGISTRY`] using the same single-write-lock `activate()`
/// path as cached/remote installs. No reader ever observes a half-built
/// registry, and a parse failure leaves the previous registry untouched.
///
/// `catalog_json` is the JSON form of the planned `ResolvedCatalog`
/// (`phoenix-model-config`, architecture plan §5.2). To avoid coupling this
/// contract crate to a type that has not landed yet, the adapter accepts both
/// shapes without defining a competing model type:
///
/// * a bare array of canonical models (`[{"id": "openai/gpt-4o-mini", ...}]`);
/// * an envelope object (`{"models": [...]}`), which is what a serialized
///   `ResolvedCatalog` is expected to emit.
///
/// COMPATIBILITY RISK: if the Wave 1 `ResolvedCatalog` serializer uses a
/// different envelope key or a renamed price field, adjust `parse` below —
/// do not add a second `CanonicalModel` definition here. The V2 flag
/// (`PHOENIX_MODEL_CONFIG_V2`) is owned by the caller/service; this primitive
/// is intentionally unconditional so composition can choose when to install.
///
/// # Errors
///
/// Returns an error when `catalog_json` is not a valid catalog snapshot or the
/// registry lock is poisoned; the previously active registry is left intact.
pub fn activate_from_runtime(catalog_json: &str) -> Result<()> {
    let registry = runtime_registry_from_json(catalog_json)?;
    activate(registry)
}

/// Installs the registry from an explicit generated catalog file.
///
/// Returns `Ok(true)` when the runtime JSON was installed, `Ok(false)` when the
/// file is absent (build.rs catalog stays active), and `Err` only when a file
/// exists but cannot be parsed — in which case the previously active
/// (last-good) registry is left untouched by [`activate_from_runtime`]'s
/// all-or-nothing install.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read, or its content is
/// rejected by [`activate_from_runtime`]; the last-good registry stays active.
pub fn activate_from_generated_file(path: impl AsRef<Path>) -> Result<bool> {
    let path = path.as_ref();
    if !path.is_file() {
        return Ok(false);
    }
    let content =
        std::fs::read_to_string(path).context("Failed to read generated model catalog")?;
    activate_from_runtime(&content)?;
    Ok(true)
}

/// Default startup path: the generated `model-catalog.json` wins when it is
/// present; the build.rs catalog remains authoritative when it is absent or
/// invalid. Invalid input is logged and treated as last-good — never fatal.
pub fn activate_default() -> bool {
    let Some(path) = runtime_catalog_path() else {
        return false;
    };
    match activate_from_generated_file(path) {
        Ok(installed) => installed,
        Err(error) => {
            tracing::warn!(
                %error,
                "generated model catalog rejected; keeping last-good registry"
            );
            false
        }
    }
}

fn runtime_registry_from_json(catalog_json: &str) -> Result<CanonicalModelRegistry> {
    let value: serde_json::Value =
        serde_json::from_str(catalog_json).context("Failed to parse runtime model catalog JSON")?;
    let mut models = match &value {
        serde_json::Value::Array(_) => value.clone(),
        serde_json::Value::Object(_) => value
            .get("models")
            .context("Runtime model catalog JSON has no `models` array")?
            .clone(),
        _ => bail!("Runtime model catalog JSON must be an array or an object"),
    };
    if !models.is_array() {
        bail!("Runtime model catalog `models` field must be an array");
    }
    normalize_runtime_models(&mut models);
    CanonicalModelRegistry::from_json(&models.to_string())
}

/// Maps the generated `models.toml`-derived entry shape (`canonical_id`,
/// `display_name`, `cost_per_million`, `context_window`) onto the canonical
/// registry fields. Entries that already use canonical field names pass
/// through untouched. This stays inside the adapter: no second model type.
fn normalize_runtime_models(models: &mut serde_json::Value) {
    let Some(entries) = models.as_array_mut() else {
        return;
    };
    for entry in entries {
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        if !object.contains_key("id") {
            if let Some(id) = object.get("canonical_id").cloned() {
                object.insert("id".to_string(), id);
            }
        }
        if !object.contains_key("name") {
            if let Some(name) = object.get("display_name").cloned() {
                object.insert("name".to_string(), name);
            }
        }
        if !object.contains_key("tool_call") {
            object.insert("tool_call".to_string(), serde_json::json!(true));
        }
        if !object.contains_key("cost") {
            if let Some(cost) = object.get("cost_per_million").cloned() {
                object.insert("cost".to_string(), cost);
            }
        }
        if !object.contains_key("limit") {
            let mut limit = serde_json::Map::new();
            if let Some(context) = object.get("context_window").cloned() {
                limit.insert("context".to_string(), context);
            }
            if let Some(output) = object.get("max_output_tokens").cloned() {
                limit.insert("output".to_string(), output);
            }
            object.insert("limit".to_string(), serde_json::Value::Object(limit));
        }
    }
}

/// Activates a registry from a cached models.dev catalog file.
///
/// Returns `Ok(false)` when the cache file is absent.
///
/// # Errors
///
/// Returns an error when the cached file cannot be read or parsed, or the
/// registry lock is poisoned.
pub fn load_cached_catalog(cache_dir: &Path) -> Result<bool> {
    let path = cache_dir.join(CATALOG_FILENAME);
    if !path.exists() {
        return Ok(false);
    }
    let content = std::fs::read_to_string(path)?;
    activate(super::models_dev::from_models_dev(&content)?)?;
    Ok(true)
}

#[derive(Debug)]
pub struct RemoteCatalog {
    body: Vec<u8>,
    etag: Option<String>,
}

/// Downloads the remote catalog, honouring a cached `ETag`.
///
/// Returns `Ok(None)` when the server answers `304 Not Modified`.
///
/// # Errors
///
/// Returns an error when the HTTP request fails or the catalog exceeds the
/// size limit.
pub async fn fetch_remote_catalog(url: &str, cache_dir: &Path) -> Result<Option<RemoteCatalog>> {
    let client = reqwest::Client::builder().build()?;
    let etag_path = cache_dir.join(ETAG_FILENAME);
    let mut request = client.get(url).timeout(Duration::from_secs(15)).header(
        "User-Agent",
        "phoenix/model-catalog (https://github.com/itsPremkumar/phoenix)",
    );
    if let Ok(etag) = std::fs::read_to_string(&etag_path) {
        request = request.header(IF_NONE_MATCH, etag);
    }

    let response = request.send().await?.error_for_status()?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    if response
        .content_length()
        .is_some_and(|length| length > u64::try_from(MAX_CATALOG_BYTES).unwrap_or(u64::MAX))
    {
        bail!("remote canonical model catalog exceeds size limit");
    }
    let etag = response
        .headers()
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if body.len() + chunk.len() > MAX_CATALOG_BYTES {
            bail!("remote canonical model catalog exceeds size limit");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Some(RemoteCatalog { body, etag }))
}

impl RemoteCatalog {
    /// Parses, caches and activates the downloaded catalog.
    ///
    /// # Errors
    ///
    /// Returns an error when the body is not UTF-8 or a valid catalog, when the
    /// cache write fails, or the registry lock is poisoned.
    pub fn install(self, cache_dir: &Path) -> Result<()> {
        let content =
            std::str::from_utf8(&self.body).context("canonical model catalog is not UTF-8")?;
        let registry = super::models_dev::from_models_dev(content)?;

        std::fs::create_dir_all(cache_dir)?;
        atomic_write(&cache_dir.join(CATALOG_FILENAME), &self.body)?;
        if let Some(etag) = self.etag {
            atomic_write(&cache_dir.join(ETAG_FILENAME), etag.as_bytes())?;
        }
        activate(registry)
    }
}

fn atomic_write(destination: &Path, content: &[u8]) -> Result<()> {
    let temporary = destination.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    std::fs::write(&temporary, content)?;
    if let Err(error) = std::fs::rename(&temporary, destination) {
        if let Err(cleanup) = std::fs::remove_file(&temporary) {
            tracing::debug!(%cleanup, "failed to remove temporary catalog file");
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Both install tests swap the process-wide ACTIVE_REGISTRY; serialize them.
    static REGISTRY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn registry_test_guard() -> std::sync::MutexGuard<'static, ()> {
        REGISTRY_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn rejects_empty_duplicate_and_malformed_catalogs() {
        assert!(CanonicalModelRegistry::from_json("[]").is_err());
        let model = r#"{"id":"openai/test","name":"Test","tool_call":true}"#;
        assert!(CanonicalModelRegistry::from_json(&format!("[{model},{model}]")).is_err());
        assert!(CanonicalModelRegistry::from_json(
            r#"[{"id":"invalid","name":"Test","tool_call":true}]"#
        )
        .is_err());
    }

    #[test]
    fn runtime_registry_accepts_the_generated_catalog_shape() {
        let payload = serde_json::json!({
            "models": [{
                "canonical_id": "zzz-gen/probe",
                "display_name": "Generated probe",
                "provider": "openrouter",
                "upstream_name": "zzz-gen/probe",
                "context_window": 100_000,
                "max_output_tokens": 4_096,
                "cost_per_million": {"input": 0.15, "output": 0.6, "cache_read": 0.075, "cache_write": 0},
                "tags": ["chat"],
                "enabled": true,
            }],
        })
        .to_string();
        let registry = runtime_registry_from_json(&payload).expect("generated shape");
        let model = registry.get("zzz-gen", "probe").expect("normalized id");
        assert_eq!(model.name, "Generated probe");
        assert_eq!(model.cost.input, Some(0.15));
        assert_eq!(model.limit.context, 100_000);
    }

    #[test]
    fn runtime_install_is_atomic_and_reversible() {
        let _guard = registry_test_guard();
        // Snapshot the bundled registry first, and drop the read guard before
        // taking the write lock (otherwise this test would deadlock).
        let original = {
            let guard = CanonicalModelRegistry::bundled().expect("bundled registry");
            (*guard).clone()
        };
        let baseline = original.count();

        let mut models: Vec<serde_json::Value> = original
            .all_models()
            .into_iter()
            .map(|model| serde_json::to_value(model).expect("serializable canonical model"))
            .collect();
        models.push(serde_json::json!({
            "id": "zzz-v2/probe-model",
            "name": "Runtime probe",
            "tool_call": false,
        }));
        let payload = serde_json::json!({ "models": models }).to_string();

        // A rejected candidate changes nothing: all-or-nothing install.
        assert!(activate_from_runtime("{not json").is_err());
        assert!(activate_from_runtime(r#"{"wrong_key":[]}"#).is_err());
        assert_eq!(
            CanonicalModelRegistry::bundled()
                .expect("registry intact")
                .count(),
            baseline
        );

        // A valid install is visible through the very same guard readers use.
        activate_from_runtime(&payload).expect("runtime install");
        {
            let guard = CanonicalModelRegistry::bundled().expect("runtime registry");
            assert_eq!(guard.count(), baseline + 1);
            assert!(guard.get("zzz-v2", "probe-model").is_some());
        }

        // Rollback restores the previous registry, so the flag can be turned
        // off without a restart or a stale catalog leaking into other tests.
        activate(original).expect("restore bundled registry");
        let restored = CanonicalModelRegistry::bundled().expect("restored registry");
        assert_eq!(restored.count(), baseline);
        assert!(restored.get("zzz-v2", "probe-model").is_none());
    }

    #[test]
    fn generated_file_activation_prefers_runtime_json_and_keeps_last_good_on_failure() {
        let _guard = registry_test_guard();
        let original = {
            let guard = CanonicalModelRegistry::bundled().expect("bundled registry");
            (*guard).clone()
        };
        let baseline = original.count();

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("model-catalog.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "models": [{
                    "canonical_id": "zzz-default/probe",
                    "display_name": "Default probe",
                    "provider": "openrouter",
                    "upstream_name": "zzz-default/probe",
                    "context_window": 100_000,
                    "max_output_tokens": 4_096,
                    "cost_per_million": {
                        "input": 0.15, "output": 0.6, "cache_read": 0.075, "cache_write": 0,
                    },
                    "tags": ["chat"],
                    "enabled": true,
                }],
            })
            .to_string(),
        )
        .expect("write generated catalog");

        assert!(
            activate_from_generated_file(&path).expect("install generated catalog"),
            "an existing generated file is the default activation path"
        );
        {
            let guard = CanonicalModelRegistry::bundled().expect("runtime registry");
            assert_eq!(guard.count(), 1);
            assert!(guard.get("zzz-default", "probe").is_some());
        }

        activate(original.clone()).expect("restore last-good registry");
        assert_eq!(CanonicalModelRegistry::bundled().unwrap().count(), baseline);

        // Absent file: nothing installed, no crash.
        let absent = dir.path().join("absent.json");
        assert!(!activate_from_generated_file(&absent).expect("absent file"));
        assert_eq!(CanonicalModelRegistry::bundled().unwrap().count(), baseline);

        // Damaged file: surfaced as an error, last-good registry untouched.
        std::fs::write(&path, "{broken").expect("damage generated catalog");
        assert!(activate_from_generated_file(&path).is_err());
        assert_eq!(CanonicalModelRegistry::bundled().unwrap().count(), baseline);
    }
}
