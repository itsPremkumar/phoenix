use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::model_catalog::bundled::{
    load_bundled_models_with_base_url, load_bundled_models_with_runtime_source, BundledAssets,
};
use crate::model_catalog::cache::{CatalogCache, RefreshOptions, PUBLIC_SCOPE};
use crate::model_catalog::fetch::{CatalogFetcher, MODEL_CATALOG_URL};
use crate::model_catalog::phoenix_inference::{
    merge_phoenix_inference_models, phoenix_inference_base_url,
    resolve_phoenix_inference_sentinels, PhoenixInferenceCatalog, PhoenixInferenceCredentials,
};
use crate::model_catalog::pinning::{parse_provider_model_catalog, PinnedTemplates};
use crate::model_catalog::transports;
use crate::model_catalog::Model;

pub const PROVIDER_CATALOG_CACHE_FILE: &str = "provider-model-catalog.v1.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshTrigger {
    Startup,
    Hourly,
    PickerOpen,
    AuthChange,
}

impl RefreshTrigger {
    #[must_use]
    pub fn forced(self) -> bool {
        matches!(self, RefreshTrigger::Startup | RefreshTrigger::AuthChange)
    }
}

#[derive(Debug, Clone)]
pub struct PhoenixCredentials {
    pub api_key: String,
    pub team_id: Option<String>,
}

impl PhoenixCredentials {
    fn as_inference(&self) -> PhoenixInferenceCredentials {
        PhoenixInferenceCredentials {
            api_key: self.api_key.clone(),
            team_id: self.team_id.clone(),
        }
    }
}

/// Last Phoenix Inference scope observed by [`ModelCatalog::credentials_changed`].
#[derive(Clone, Default)]
enum ObservedScope {
    /// Nothing observed yet; fall back to the scope stored by the inference client.
    #[default]
    Never,
    /// The scope passed on the previous call (`None` when the caller was anonymous).
    Observed(Option<String>),
}

pub struct ModelCatalog {
    provider_cache: CatalogCache<Vec<Model>>,
    phoenix_inference: PhoenixInferenceCatalog,
    bundled: BundledAssets,
    templates: PinnedTemplates,
    compiled: Arc<Vec<Model>>,
    phoenix_base_url: Arc<str>,
    /// Runtime `config/generated/model-catalog.json`, read on every resolve()
    /// by default. `None` (explicit `PHOENIX_MODEL_CONFIG_V2=off`, no file, or
    /// a test seam) keeps the legacy cache/bundled/compiled chain.
    runtime_catalog_path: Option<PathBuf>,
    hourly_loop: OnceLock<()>,
    phoenix_scope_seen: Mutex<ObservedScope>,
}

impl ModelCatalog {
    #[must_use]
    pub fn new(models_dir: Option<PathBuf>) -> Self {
        Self::with_urls(
            models_dir,
            None,
            MODEL_CATALOG_URL,
            &phoenix_inference_base_url(),
        )
    }

    #[must_use]
    pub fn with_bundled_dir(models_dir: Option<PathBuf>, bundled_dir: Option<PathBuf>) -> Self {
        Self::with_urls(
            models_dir,
            bundled_dir,
            MODEL_CATALOG_URL,
            &phoenix_inference_base_url(),
        )
    }

    pub fn with_urls(
        models_dir: Option<PathBuf>,
        bundled_dir: Option<PathBuf>,
        model_catalog_url: &str,
        phoenix_base_url: &str,
    ) -> Self {
        let templates = PinnedTemplates::from_compiled();
        let mut compiled = transports::compiled_models().to_vec();
        // Plan §2.4 Patch D. The default path now resolves `""` sentinels
        // against the endpoint fixed at construction time; only an explicit
        // `PHOENIX_MODEL_CONFIG_V2=off` keeps the byte-for-byte legacy clones.
        if transports::v2_enabled() {
            resolve_phoenix_inference_sentinels(&mut compiled, phoenix_base_url);
        }
        let compiled = Arc::new(compiled);
        let runtime_catalog_path = if transports::v2_enabled() {
            transports::runtime_catalog_path()
        } else {
            None
        };
        let pin_templates = templates.clone();
        let parse: crate::model_catalog::cache::CatalogParse<Vec<Model>> =
            Arc::new(move |payload, _scope| parse_provider_model_catalog(payload, &pin_templates));
        let cache_path = models_dir
            .as_ref()
            .map(|dir| dir.join(PROVIDER_CATALOG_CACHE_FILE));
        Self {
            provider_cache: CatalogCache::new(
                model_catalog_url,
                cache_path,
                Arc::new(CatalogFetcher::new()),
                parse,
            ),
            phoenix_inference: PhoenixInferenceCatalog::with_base_url(models_dir, phoenix_base_url),
            bundled: bundled_dir
                .map_or_else(BundledAssets::at_package_root, BundledAssets::from_dir),
            templates,
            compiled,
            phoenix_base_url: Arc::from(phoenix_base_url),
            runtime_catalog_path,
            hourly_loop: OnceLock::new(),
            phoenix_scope_seen: Mutex::new(ObservedScope::Never),
        }
    }

    /// Overrides the generated-catalog path explicitly (composition roots and
    /// tests can inject a path without touching process-global environment).
    #[must_use]
    pub fn with_runtime_catalog_path(mut self, path: Option<PathBuf>) -> Self {
        self.runtime_catalog_path = path;
        self
    }

    /// The runtime catalog path currently in use, if V2 discovered one.
    #[must_use]
    pub fn runtime_catalog_path(&self) -> Option<&Path> {
        self.runtime_catalog_path.as_deref()
    }

    /// Reads the generated catalog from disk on every call, so edits apply
    /// without a restart. Sentinel base URLs are resolved against the endpoint
    /// fixed at construction time; a missing/damaged file returns `None` and
    /// lets the legacy cache/bundled/compiled chain take over.
    fn runtime_catalog_models(&self) -> Option<Vec<Model>> {
        let mut models = transports::load_runtime_models_from_path(self.runtime_catalog_path()?)?;
        resolve_phoenix_inference_sentinels(&mut models, &self.phoenix_base_url);
        Some(append_offline_phoenix_models(
            models,
            &self.phoenix_base_url,
        ))
    }

    pub fn phoenix_inference_base_url(&self) -> &str {
        &self.phoenix_base_url
    }

    pub fn credentials_changed(&self, credentials: Option<&PhoenixCredentials>) -> bool {
        let current = credentials.map(|credentials| {
            self.phoenix_inference
                .scope_for(&credentials.as_inference())
        });
        let mut seen = self
            .phoenix_scope_seen
            .lock()
            .expect("scope observation lock");
        let last = match &*seen {
            ObservedScope::Never => self.phoenix_inference.stored_scope(),
            ObservedScope::Observed(scope) => scope.clone(),
        };
        *seen = ObservedScope::Observed(current.clone());
        last != current
    }

    pub fn resolve(&self, credentials: Option<&PhoenixCredentials>) -> Vec<Model> {
        // Runtime by default: the generated JSON cache on disk is the source
        // of truth and is re-read on every resolve() so config edits need no
        // recompile/restart. An explicit `off`, a missing/damaged file, or the
        // test seam makes this None and the old chain is untouched.
        let base = match self.runtime_catalog_models() {
            Some(runtime) => runtime,
            None => match self.provider_cache.get(PUBLIC_SCOPE) {
                Some(remote) => {
                    if transports::v2_enabled() {
                        append_offline_phoenix_models(remote, &self.phoenix_base_url)
                    } else {
                        let mut models = remote;
                        for model in transports::phoenix_inference_offline_entries() {
                            models.push(model);
                        }
                        models
                    }
                }
                // Use the endpoint resolved once at construction time so a later
                // env change cannot make the bundled loader disagree with the
                // catalog's own Phoenix-inference client.
                None => match self.bundled.read_models().and_then(|asset| {
                    load_bundled_models_with_runtime_source(
                        &asset,
                        &self.templates,
                        self.phoenix_base_url.as_ref(),
                        transports::v2_enabled(),
                    )
                }) {
                    Some(bundled) => bundled,
                    None => self.compiled.as_ref().clone(),
                },
            },
        };
        let live = credentials
            .and_then(|credentials| self.phoenix_inference.get(&credentials.as_inference()));
        match live {
            Some(live) => merge_phoenix_inference_models(&base, Some(&live)),
            None => base,
        }
    }

    pub fn trigger_refresh(self: &Arc<Self>, trigger: RefreshTrigger) {
        self.trigger_refresh_with_credentials(trigger, None);
    }

    pub fn trigger_refresh_with_credentials(
        self: &Arc<Self>,
        trigger: RefreshTrigger,
        credentials: Option<PhoenixCredentials>,
    ) {
        let catalog = Arc::clone(self);
        tokio::spawn(async move {
            let force = trigger.forced();
            let refreshed = catalog
                .provider_cache
                .refresh(
                    PUBLIC_SCOPE,
                    RefreshOptions {
                        force,
                        headers: Vec::new(),
                        is_current: None,
                    },
                )
                .await;
            if let Some(credentials) = credentials {
                let inference = credentials.as_inference();
                catalog.phoenix_inference.refresh(&inference, force).await;
            }
            tracing::debug!(
                trigger = ?trigger,
                refreshed = refreshed.map(|models| models.len()),
                "catalog refresh settled"
            );
        });
    }

    pub fn spawn_hourly_refresh(
        self: &Arc<Self>,
        credentials: impl Fn() -> Option<PhoenixCredentials> + Send + Sync + 'static,
    ) {
        if self.hourly_loop.set(()).is_err() {
            return;
        }
        let catalog = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(
                crate::model_catalog::CATALOG_REFRESH_INTERVAL_MS,
            ));
            loop {
                interval.tick().await;
                let credentials = credentials();
                catalog.trigger_refresh_with_credentials(RefreshTrigger::Hourly, credentials);
            }
        });
    }

    pub async fn refresh(&self, force: bool) -> Option<Vec<Model>> {
        self.provider_cache
            .refresh(
                PUBLIC_SCOPE,
                RefreshOptions {
                    force,
                    headers: Vec::new(),
                    is_current: None,
                },
            )
            .await
    }

    pub async fn refresh_with_credentials(
        &self,
        force: bool,
        credentials: Option<&PhoenixCredentials>,
    ) {
        self.provider_cache
            .refresh(
                PUBLIC_SCOPE,
                RefreshOptions {
                    force,
                    headers: Vec::new(),
                    is_current: None,
                },
            )
            .await;
        if let Some(credentials) = credentials {
            let inference = credentials.as_inference();
            self.phoenix_inference.refresh(&inference, force).await;
        }
    }
}

/// Joins the compiled offline Phoenix-inference entries, resolving any base-URL
/// sentinel against the catalog's own endpoint (plan §2.4 Patch D/F). Used only
/// by the V2 source so the legacy chain keeps its original append semantics.
fn append_offline_phoenix_models(mut models: Vec<Model>, phoenix_base_url: &str) -> Vec<Model> {
    let mut offline = transports::phoenix_inference_offline_entries();
    resolve_phoenix_inference_sentinels(&mut offline, phoenix_base_url);
    for model in offline {
        if !models
            .iter()
            .any(|existing| existing.id == model.id && existing.provider == model.provider)
        {
            models.push(model);
        }
    }
    models
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn models_json(ids: &[&str]) -> String {
        let compiled = transports::compiled_models();
        let anthropic = compiled
            .iter()
            .find(|m| m.provider == "anthropic")
            .expect("compiled anthropic");
        let models: Vec<serde_json::Value> = ids
            .iter()
            .map(|id| {
                json!({
                    "id": id,
                    "name": id,
                    "api": anthropic.api,
                    "provider": anthropic.provider,
                    "baseUrl": anthropic.base_url,
                    "reasoning": false,
                    "input": ["text"],
                    "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
                    "contextWindow": 128_000,
                    "maxTokens": 4_096,
                })
            })
            .collect();
        serde_json::to_string(&json!({"schemaVersion": 1, "models": models})).unwrap()
    }

    #[test]
    fn compiled_fallback_when_no_cache_and_no_bundled_asset() {
        let dir = tempfile::tempdir().unwrap();
        // Force the legacy chain: with V2 on by default the repo's generated
        // catalog would otherwise be discovered from an ancestor directory.
        let catalog =
            ModelCatalog::with_bundled_dir(Some(dir.path().into()), Some(dir.path().into()))
                .with_runtime_catalog_path(None);
        let models = catalog.resolve(None);
        assert_eq!(
            models.len(),
            transports::compiled_models().len(),
            "compiled fallback"
        );
    }

    #[test]
    fn bundled_asset_beats_compiled_fallback() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.bundled.json"),
            models_json(&["bundled-a"]),
        )
        .unwrap();
        let catalog = ModelCatalog::with_bundled_dir(None, Some(dir.path().into()))
            .with_runtime_catalog_path(None);
        let models = catalog.resolve(None);
        assert_eq!(
            models.len(),
            111,
            "1 pinned bundled entry + 110 offline phoenix-inference entries"
        );
        assert!(models.iter().any(|m| m.id == "bundled-a"));
    }

    #[test]
    fn bundled_models_follow_the_catalog_resolved_base_url() {
        const RESOLVED: &str = "http://catalog.test/api/v1";
        let dir = tempfile::tempdir().unwrap();
        let pi_model = |id: &str, base_url: &str| {
            json!({
                "id": id,
                "name": id,
                "api": "openai-completions",
                "provider": "phoenix-inference",
                "baseUrl": base_url,
                "reasoning": false,
                "input": ["text"],
                "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
                "contextWindow": 128_000,
                "maxTokens": 4_096,
            })
        };
        let mut bundled: Vec<serde_json::Value> =
            serde_json::from_str::<serde_json::Value>(&models_json(&["bundled-anchor"])).unwrap()
                ["models"]
                .as_array()
                .unwrap()
                .clone();
        bundled.push(pi_model("pi-resolved", RESOLVED));
        bundled.push(pi_model(
            "pi-fallback",
            crate::model_catalog::phoenix_inference::PHOENIX_INFERENCE_BASE_URL_FALLBACK,
        ));
        std::fs::write(
            dir.path()
                .join(crate::model_catalog::bundled::PACKAGED_MODEL_CATALOG_FILE),
            serde_json::to_string(&json!({"schemaVersion": 1, "models": bundled})).unwrap(),
        )
        .unwrap();
        let catalog =
            ModelCatalog::with_urls(None, Some(dir.path().into()), MODEL_CATALOG_URL, RESOLVED)
                .with_runtime_catalog_path(None);
        assert_eq!(catalog.phoenix_inference_base_url(), RESOLVED);
        let models = catalog.resolve(None);
        assert!(models.iter().any(|model| model.id == "pi-resolved"));
        assert!(
            !models.iter().any(|model| model.id == "pi-fallback"),
            "the catalog resolver is the single source of truth"
        );
    }

    #[test]
    fn disk_cache_beats_bundled_asset() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.bundled.json"),
            models_json(&["bundled-a"]),
        )
        .unwrap();
        let snapshot = json!({
            "url": MODEL_CATALOG_URL,
            "scope": PUBLIC_SCOPE,
            "fetchedAt": 1,
            "payload": serde_json::from_str::<serde_json::Value>(&models_json(&["cached-a"])).unwrap(),
        });
        std::fs::write(
            dir.path().join(PROVIDER_CATALOG_CACHE_FILE),
            serde_json::to_string(&snapshot).unwrap(),
        )
        .unwrap();
        let catalog =
            ModelCatalog::with_bundled_dir(Some(dir.path().into()), Some(dir.path().into()))
                .with_runtime_catalog_path(None);
        let models = catalog.resolve(None);
        assert!(models.iter().any(|m| m.id == "cached-a"));
        assert!(!models.iter().any(|m| m.id == "bundled-a"), "cache wins");
    }

    #[test]
    fn damaged_cache_file_falls_back_to_bundled() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.bundled.json"),
            models_json(&["bundled-a"]),
        )
        .unwrap();
        std::fs::write(dir.path().join(PROVIDER_CATALOG_CACHE_FILE), "{broken").unwrap();
        let catalog =
            ModelCatalog::with_bundled_dir(Some(dir.path().into()), Some(dir.path().into()))
                .with_runtime_catalog_path(None);
        let models = catalog.resolve(None);
        assert!(models.iter().any(|m| m.id == "bundled-a"));
    }

    #[test]
    fn mid_session_refresh_never_retargets_the_active_model() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("models.bundled.json"),
            models_json(&["bundled-a"]),
        )
        .unwrap();
        let catalog =
            ModelCatalog::with_bundled_dir(Some(dir.path().into()), Some(dir.path().into()))
                .with_runtime_catalog_path(None);
        let before = catalog.resolve(None);
        let active = before
            .iter()
            .find(|m| m.id == "bundled-a")
            .expect("active model")
            .clone();
        let snapshot = json!({
            "url": MODEL_CATALOG_URL,
            "scope": PUBLIC_SCOPE,
            "fetchedAt": 2,
            "payload": serde_json::from_str::<serde_json::Value>(&models_json(&["new-model"])).unwrap(),
        });
        std::fs::write(
            dir.path().join(PROVIDER_CATALOG_CACHE_FILE),
            serde_json::to_string(&snapshot).unwrap(),
        )
        .unwrap();
        assert_eq!(active.id, "bundled-a");
        assert_eq!(
            active.base_url,
            transports::compiled_models()
                .iter()
                .find(|m| m.provider == "anthropic")
                .unwrap()
                .base_url
        );
    }

    #[test]
    fn triggers_force_per_trigger_kind() {
        assert!(RefreshTrigger::Startup.forced());
        assert!(RefreshTrigger::AuthChange.forced());
        assert!(!RefreshTrigger::Hourly.forced());
        assert!(!RefreshTrigger::PickerOpen.forced());
    }

    fn phoenix_snapshot_payload() -> serde_json::Value {
        let data: Vec<serde_json::Value> = transports::phoenix_inference_offline_entries()
            .iter()
            .map(|model| {
                json!({
                    "id": model.id,
                    "display_name": model.name,
                    "pricing": {
                        "input_usd_per_mtok": model.cost.input.as_f64(),
                        "output_usd_per_mtok": model.cost.output.as_f64(),
                    },
                    "specs": {
                        "context_window": model.context_window,
                        "max_output_tokens": model.max_tokens,
                        "supports_reasoning": model.reasoning,
                        "modalities": {"input": ["text"], "output": ["text"]},
                    },
                })
            })
            .collect();
        json!({ "data": data })
    }

    fn write_phoenix_snapshot(dir: &std::path::Path, credentials: &PhoenixCredentials) {
        let scope = crate::model_catalog::phoenix_inference::scope_key(
            &credentials.api_key,
            credentials.team_id.as_deref().unwrap_or_default(),
        );
        let snapshot = json!({
            "url": "http://catalog.test/api/v1/models",
            "scope": scope,
            "fetchedAt": 1,
            "payload": phoenix_snapshot_payload(),
        });
        std::fs::write(
            dir.join("phoenix-inference-models-cache.json"),
            serde_json::to_string(&snapshot).unwrap(),
        )
        .unwrap();
    }

    fn account(api_key: &str, team_id: &str) -> PhoenixCredentials {
        PhoenixCredentials {
            api_key: api_key.to_string(),
            team_id: Some(team_id.to_string()),
        }
    }

    fn hermetic_catalog(dir: &std::path::Path) -> ModelCatalog {
        ModelCatalog::with_urls(
            Some(dir.to_path_buf()),
            Some(dir.to_path_buf()),
            "http://catalog.test/catalog",
            "http://catalog.test/api/v1",
        )
    }

    #[test]
    fn first_observation_after_a_restart_compares_against_the_stored_scope() {
        let dir = tempfile::tempdir().unwrap();
        let account_a = account("sk-a", "team-a");
        write_phoenix_snapshot(dir.path(), &account_a);

        let catalog = hermetic_catalog(dir.path());
        assert!(!catalog.credentials_changed(Some(&account_a)));
        assert!(!catalog.credentials_changed(Some(&account_a)));
        let account_b = account("sk-b", "team-b");
        assert!(catalog.credentials_changed(Some(&account_b)));
        assert!(!catalog.credentials_changed(Some(&account_b)));
        assert!(catalog.credentials_changed(None));
        assert!(!catalog.credentials_changed(None));
    }

    #[test]
    fn first_observation_without_a_stored_snapshot_seeds_no_scope() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = hermetic_catalog(dir.path());
        assert!(!catalog.credentials_changed(None));
        let account_a = account("sk-a", "team-a");
        assert!(catalog.credentials_changed(Some(&account_a)));
        assert!(!catalog.credentials_changed(Some(&account_a)));
    }

    #[test]
    fn runtime_generated_catalog_wins_then_falls_back_when_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model-catalog.json");
        std::fs::write(&path, models_json(&["runtime-anchor"])).unwrap();
        let catalog =
            ModelCatalog::with_bundled_dir(Some(dir.path().into()), Some(dir.path().into()))
                .with_runtime_catalog_path(Some(path.clone()));
        assert_eq!(catalog.runtime_catalog_path(), Some(path.as_path()));
        assert!(
            catalog
                .resolve(None)
                .iter()
                .any(|m| m.id == "runtime-anchor"),
            "the on-disk generated catalog is the V2 source of truth"
        );

        std::fs::write(&path, "{broken").unwrap();
        let fallback = catalog.resolve(None);
        assert!(!fallback.iter().any(|m| m.id == "runtime-anchor"));
        assert_eq!(
            fallback.len(),
            transports::compiled_models().len(),
            "a damaged runtime file keeps the legacy compiled fallback"
        );
    }

    #[test]
    fn absent_runtime_catalog_keeps_the_legacy_chain_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-model-catalog.json");
        let catalog =
            ModelCatalog::with_bundled_dir(Some(dir.path().into()), Some(dir.path().into()))
                .with_runtime_catalog_path(Some(missing.clone()));
        assert_eq!(catalog.runtime_catalog_path(), Some(missing.as_path()));
        let resolved = catalog.resolve(None);
        assert_eq!(
            resolved.len(),
            transports::compiled_models().len(),
            "an absent generated file is a last-good signal, not a crash"
        );
    }

    #[test]
    fn runtime_catalog_resolves_phoenix_inference_sentinels_at_the_boundary() {
        const RESOLVED: &str = "http://catalog.test/api/v1";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model-catalog.json");
        let value: serde_json::Value =
            serde_json::from_str(&models_json(&["vendor/runtime-pi"])).unwrap();
        let mut model = value["models"][0].clone();
        model["provider"] = json!("phoenix-inference");
        model["api"] = json!("openai-completions");
        model["baseUrl"] = json!("");
        std::fs::write(
            &path,
            json!({"schemaVersion": 1, "models": [model]}).to_string(),
        )
        .unwrap();
        let catalog = ModelCatalog::with_urls(
            Some(dir.path().into()),
            Some(dir.path().into()),
            MODEL_CATALOG_URL,
            RESOLVED,
        )
        .with_runtime_catalog_path(Some(path));
        let resolved = catalog.resolve(None);
        let runtime = resolved
            .iter()
            .find(|model| model.id == "vendor/runtime-pi")
            .expect("runtime entry");
        assert_eq!(
            runtime.base_url, RESOLVED,
            "the unresolved sentinel is bound to the catalog's endpoint"
        );
    }

    #[test]
    fn chain_and_bundled_share_the_env_derived_phoenix_inference_endpoint() {
        let configured = "https://gateway.example/api/v1";
        let _guard = env_lock::lock_env([(
            crate::model_catalog::phoenix_inference::PHOENIX_INFERENCE_BASE_URL_ENV,
            Some(configured),
        )]);
        let template = transports::phoenix_inference_offline_entries()
            .into_iter()
            .next()
            .expect("compiled phoenix-inference template");
        let dir = tempfile::tempdir().unwrap();
        let mut models: Vec<serde_json::Value> =
            serde_json::from_str::<serde_json::Value>(&models_json(&["bundled-anchor"])).unwrap()
                ["models"]
                .as_array()
                .unwrap()
                .clone();
        models.push(json!({
            "id": "vendor/env-model",
            "name": "vendor/env-model",
            "api": template.api,
            "provider": "phoenix-inference",
            "baseUrl": configured,
            "reasoning": false,
            "input": ["text"],
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
            "contextWindow": 128_000,
            "maxTokens": 4_096,
        }));
        let asset = json!({"schemaVersion": 1, "models": models});
        std::fs::write(
            dir.path()
                .join(crate::model_catalog::bundled::PACKAGED_MODEL_CATALOG_FILE),
            asset.to_string(),
        )
        .unwrap();

        let catalog = ModelCatalog::with_bundled_dir(None, Some(dir.path().into()))
            .with_runtime_catalog_path(None);
        assert_eq!(catalog.phoenix_inference_base_url(), configured);
        let resolved = catalog.resolve(None);
        assert!(
            resolved.iter().any(|model| model.id == "vendor/env-model"),
            "bundled filtering uses the same env-derived resolver as the chain"
        );
    }
}
