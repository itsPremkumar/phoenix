use std::path::{Path, PathBuf};

use crate::model_catalog::pinning::{pin_catalog_models, PinnedTemplates};
use crate::model_catalog::phoenix_inference::{
    is_joinable_bundled_phoenix_inference_model, is_private_phoenix_inference_model_id,
    PHOENIX_INFERENCE_BASE_URL_SENTINEL,
};
use crate::model_catalog::schema::{parse_model_catalog, InvalidEntries};
use crate::model_catalog::transports;
use crate::model_catalog::Model;

pub const PACKAGED_MODEL_CATALOG_FILE: &str = "models.bundled.json";

pub const PACKAGED_MCP_CATALOG_FILE: &str = "mcp-services.bundled.json";

#[derive(Debug, Clone)]
pub struct BundledAssets {
    dir: PathBuf,
}

impl BundledAssets {
    pub fn package_dir() -> PathBuf {
        std::env::var_os("PI_PACKAGE_DIR")
            .filter(|value| !value.is_empty())
            .map_or_else(
                || {
                    std::env::current_exe()
                        .ok()
                        .and_then(|exe| exe_dir_of(&exe))
                        .unwrap_or_default()
                },
                PathBuf::from,
            )
    }

    #[must_use]
    pub fn at_package_root() -> Self {
        Self {
            dir: Self::package_dir(),
        }
    }

    pub fn from_dir(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    #[must_use]
    pub fn read_models(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join(PACKAGED_MODEL_CATALOG_FILE)).ok()
    }

    #[must_use]
    pub fn read_mcp_services(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join(PACKAGED_MCP_CATALOG_FILE)).ok()
    }
}

/// Default compatibility entry point: resolves the endpoint from the
/// environment on every call and, now that V2 is on by default, resolves
/// Phoenix-inference sentinels. Prefer
/// [`load_bundled_models_with_base_url`] with the single endpoint resolved once
/// by `ModelCatalog::with_urls` (canonical resolver:
/// `phoenix_inference::phoenix_inference_base_url`) when the legacy filter is
/// explicitly wanted.
#[must_use]
pub fn load_bundled_models(asset: &str, templates: &PinnedTemplates) -> Option<Vec<Model>> {
    load_bundled_models_with_flag(
        asset,
        templates,
        &crate::model_catalog::phoenix_inference::phoenix_inference_base_url(),
        transports::v2_enabled(),
    )
}

/// Flag-explicit seam for [`load_bundled_models`]. `true` is the default path
/// (sentinel-aware); `false` is the one-release legacy escape hatch.
#[must_use]
pub fn load_bundled_models_with_flag(
    asset: &str,
    templates: &PinnedTemplates,
    phoenix_base_url: &str,
    v2_enabled: bool,
) -> Option<Vec<Model>> {
    load_bundled_models_with_runtime_source(asset, templates, phoenix_base_url, v2_enabled)
}

/// Legacy bundled loader: joins only entries whose `baseUrl` is the resolved
/// endpoint. Deprecated as an authority — the generated catalog emits `""`
/// sentinels (plan §2.4 Patch C), which this filter would drop. Kept unchanged
/// as the fallback for `PHOENIX_MODEL_CONFIG_V2=off`; the default V2-aware path
/// is [`load_bundled_models_with_runtime_source`].
#[must_use]
pub fn load_bundled_models_with_base_url(
    asset: &str,
    templates: &PinnedTemplates,
    phoenix_base_url: &str,
) -> Option<Vec<Model>> {
    let payload: serde_json::Value = serde_json::from_str(asset).ok()?;
    let catalog = parse_model_catalog(&payload, InvalidEntries::Reject).ok()?;
    let mut models = pin_catalog_models(catalog.models.clone(), templates).ok()?;
    for model in catalog.models {
        if model.provider != "phoenix-inference"
            || model.api != "openai-completions"
            || model.base_url.as_str() != phoenix_base_url
            || is_private_phoenix_inference_model_id(&model.id)
        {
            continue;
        }
        models.push(model);
    }
    let offline = transports::phoenix_inference_offline_entries();
    for model in offline {
        if !models
            .iter()
            .any(|existing| existing.id == model.id && existing.provider == model.provider)
        {
            models.push(model);
        }
    }
    Some(models)
}

/// V2 (runtime-editable) bundled loader.
///
/// When `runtime_source` is false this delegates to the unchanged legacy
/// loader. When true, Phoenix-inference entries are joined if their `baseUrl`
/// is either the unresolved sentinel `""` or the exact endpoint resolved once
/// by `ModelCatalog::with_urls` (plan §2.4 Patch E); sentinel URLs are rewritten
/// to that endpoint before the models are returned. Private ids and other
/// endpoints are still rejected, and the compiled offline entries are still
/// appended as the last-resort fallback.
#[must_use]
pub fn load_bundled_models_with_runtime_source(
    asset: &str,
    templates: &PinnedTemplates,
    phoenix_base_url: &str,
    runtime_source: bool,
) -> Option<Vec<Model>> {
    if !runtime_source {
        return load_bundled_models_with_base_url(asset, templates, phoenix_base_url);
    }
    let payload: serde_json::Value = serde_json::from_str(asset).ok()?;
    let catalog = parse_model_catalog(&payload, InvalidEntries::Reject).ok()?;
    let mut models = pin_catalog_models(catalog.models.clone(), templates).ok()?;
    for mut model in catalog.models {
        if !is_joinable_bundled_phoenix_inference_model(&model, phoenix_base_url) {
            continue;
        }
        if model.base_url == PHOENIX_INFERENCE_BASE_URL_SENTINEL {
            model.base_url = phoenix_base_url.to_string();
        }
        if !models
            .iter()
            .any(|existing| existing.id == model.id && existing.provider == model.provider)
        {
            models.push(model);
        }
    }
    for model in transports::phoenix_inference_offline_entries() {
        if !models
            .iter()
            .any(|existing| existing.id == model.id && existing.provider == model.provider)
        {
            models.push(model);
        }
    }
    Some(models)
}

/// Convenience wrapper that reads the (now default-on) V2 flag.
#[must_use]
pub fn load_bundled_models_runtime(
    asset: &str,
    templates: &PinnedTemplates,
    phoenix_base_url: &str,
) -> Option<Vec<Model>> {
    load_bundled_models_with_flag(asset, templates, phoenix_base_url, transports::v2_enabled())
}

fn exe_dir_of(exe: &Path) -> Option<PathBuf> {
    let is_symlink =
        std::fs::symlink_metadata(exe).is_ok_and(|metadata| metadata.file_type().is_symlink());
    let resolved = if is_symlink {
        exe.canonicalize().ok()?
    } else {
        exe.to_path_buf()
    };
    resolved.parent().map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(unix)]
    #[test]
    fn a_launcher_symlink_resolves_to_the_real_payload_dir() {
        let root = tempfile::tempdir().unwrap();
        let libexec = root.path().join("libexec");
        let bin = root.path().join("bin");
        std::fs::create_dir_all(&libexec).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(libexec.join("phoenix-agent"), b"binary").unwrap();
        let launcher = bin.join("phoenix-agent");
        std::os::unix::fs::symlink(libexec.join("phoenix-agent"), &launcher).unwrap();
        let real = libexec.join("phoenix-agent");
        assert_eq!(exe_dir_of(&launcher), Some(libexec.clone()));
        assert_eq!(exe_dir_of(&real), Some(libexec));
    }

    fn asset(models: impl AsRef<[serde_json::Value]>) -> String {
        serde_json::to_string_pretty(&json!({"schemaVersion": 1, "models": models.as_ref()}))
            .unwrap()
    }

    fn entry(id: &str, provider: &str) -> serde_json::Value {
        let compiled = transports::compiled_models();
        let template = compiled
            .iter()
            .find(|m| m.provider == provider)
            .expect("compiled provider");
        json!({
            "id": id,
            "name": id,
            "api": template.api,
            "provider": template.provider,
            "baseUrl": template.base_url,
            "reasoning": false,
            "input": ["text"],
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
            "contextWindow": 128_000,
            "maxTokens": 4_096,
        })
    }

    #[test]
    fn loads_pins_and_joins_phoenix_offline_entries() {
        let asset = asset(vec![entry("m1", "anthropic"), entry("m2", "openai")]);
        let models =
            load_bundled_models(&asset, &PinnedTemplates::from_compiled()).expect("loaded");
        assert!(
            models.len() > 110,
            "pinned entries + 110 offline phoenix entries"
        );
        assert_eq!(
            models
                .iter()
                .filter(|m| m.provider == "phoenix-inference")
                .count(),
            110
        );
    }

    #[test]
    fn damaged_asset_returns_none_for_the_compiled_fallback() {
        assert!(load_bundled_models("{\"not json", &PinnedTemplates::from_compiled()).is_none());
        let damaged = asset(vec![json!({"id": "broken"})]);
        assert!(load_bundled_models(&damaged, &PinnedTemplates::from_compiled()).is_none());
    }

    fn phoenix_entry(id: &str, base_url: &str) -> serde_json::Value {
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
    }

    #[test]
    fn loader_joins_only_entries_matching_the_resolved_base_url() {
        const RESOLVED: &str = "http://catalog.test/api/v1";
        let asset = asset(vec![
            entry("bundled-anchor", "anthropic"),
            phoenix_entry("pi-resolved", RESOLVED),
            phoenix_entry(
                "pi-fallback",
                crate::model_catalog::phoenix_inference::PHOENIX_INFERENCE_BASE_URL_FALLBACK,
            ),
        ]);
        let models =
            load_bundled_models_with_base_url(&asset, &PinnedTemplates::from_compiled(), RESOLVED)
                .expect("loaded");
        assert!(models.iter().any(|model| model.id == "pi-resolved"));
        assert!(
            !models.iter().any(|model| model.id == "pi-fallback"),
            "the other endpoint must not be joined"
        );
    }

    #[test]
    fn runtime_loader_joins_empty_sentinel_but_keeps_the_legacy_filter_as_fallback() {
        const RESOLVED: &str = "http://catalog.test/api/v1";
        let asset = asset(vec![
            entry("bundled-anchor", "anthropic"),
            phoenix_entry("pi-sentinel", PHOENIX_INFERENCE_BASE_URL_SENTINEL),
            phoenix_entry(
                "pi-fallback",
                crate::model_catalog::phoenix_inference::PHOENIX_INFERENCE_BASE_URL_FALLBACK,
            ),
            phoenix_entry("pi-resolved", RESOLVED),
        ]);
        let templates = PinnedTemplates::from_compiled();

        let legacy = load_bundled_models_with_base_url(&asset, &templates, RESOLVED).unwrap();
        assert!(!legacy.iter().any(|model| model.id == "pi-sentinel"));

        let off = load_bundled_models_with_runtime_source(&asset, &templates, RESOLVED, false)
            .unwrap();
        assert_eq!(off.len(), legacy.len(), "V2 off preserves legacy behavior");

        let runtime =
            load_bundled_models_with_runtime_source(&asset, &templates, RESOLVED, true).unwrap();
        let sentinel = runtime
            .iter()
            .find(|model| model.id == "pi-sentinel")
            .expect("sentinel joined");
        assert_eq!(sentinel.base_url, RESOLVED);
        assert!(runtime.iter().any(|model| model.id == "pi-resolved"));
        assert!(
            !runtime.iter().any(|model| model.id == "pi-fallback"),
            "a different endpoint is never joined"
        );
    }

    #[test]
    fn default_flag_entry_point_resolves_sentinels_while_off_keeps_the_legacy_filter() {
        const RESOLVED: &str = "http://catalog.test/api/v1";
        let asset = asset(vec![
            entry("bundled-anchor", "anthropic"),
            phoenix_entry("pi-sentinel", PHOENIX_INFERENCE_BASE_URL_SENTINEL),
        ]);
        let templates = PinnedTemplates::from_compiled();

        let off = load_bundled_models_with_flag(&asset, &templates, RESOLVED, false).unwrap();
        assert!(!off.iter().any(|model| model.id == "pi-sentinel"));

        let default = load_bundled_models_with_flag(&asset, &templates, RESOLVED, true).unwrap();
        let sentinel = default
            .iter()
            .find(|model| model.id == "pi-sentinel")
            .expect("default path joins the sentinel");
        assert_eq!(sentinel.base_url, RESOLVED);
    }

    #[test]
    fn from_dir_reads_assets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PACKAGED_MCP_CATALOG_FILE), "{}").unwrap();
        let assets = BundledAssets::from_dir(dir.path());
        assert!(assets.read_mcp_services().is_some());
        assert!(assets.read_models().is_none());
        assert_eq!(assets.dir(), dir.path());
    }

    #[test]
    fn phoenix_entries_use_the_env_derived_endpoint_resolver() {
        let configured = "https://gateway.example/api/v1";
        let _guard = env_lock::lock_env([(
            crate::model_catalog::phoenix_inference::PHOENIX_INFERENCE_BASE_URL_ENV,
            Some(configured),
        )]);
        let template = transports::phoenix_inference_offline_entries()
            .into_iter()
            .next()
            .expect("compiled phoenix-inference template");
        let asset = asset(vec![
            entry("bundled-anchor", "anthropic"),
            json!({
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
            }),
        ]);
        let models = load_bundled_models(&asset, &PinnedTemplates::from_compiled()).unwrap();
        assert!(
            models
                .iter()
                .any(|model| model.id == "vendor/env-model" && model.base_url == configured),
            "bundled filtering resolves the endpoint from the environment"
        );
    }
}
