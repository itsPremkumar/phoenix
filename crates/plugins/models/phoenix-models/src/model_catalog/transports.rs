use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use phoenix_agent_types::ai::{ModelCost, ModelInput};
use phoenix_agent_types::JsNumber;

use crate::model_catalog::schema::InvalidEntries;
use crate::model_catalog::Model;

/// `PHOENIX_MODEL_CONFIG_V2 = off | shadow | on` (architecture plan §7).
///
/// Wave 2 cutover: the runtime-editable catalog is **on by default**. An
/// explicit `off` keeps restoring the legacy compiled/bundled path for one
/// release; `shadow` is an alias of `on` (it only adds a debug log so diff
/// reporting can be attached without a second code path).
pub(crate) const MODEL_CONFIG_V2_ENV: &str = "PHOENIX_MODEL_CONFIG_V2";

/// Generated, hash-verified JSON cache of `config/models.toml` (plan §3/§5.3).
/// It is read from disk at runtime and is never `include_str!`-embedded.
pub const RUNTIME_MODEL_CATALOG_FILE: &str = "config/generated/model-catalog.json";

/// Authoritative path override for the generated catalog (plan §3 precedence 5).
pub const RUNTIME_MODEL_CATALOG_FILE_ENV: &str = "PHOENIX_MODEL_CATALOG_FILE";

const MAX_RUNTIME_CATALOG_BYTES: usize = 32 * 1024 * 1024;

#[must_use]
pub(crate) fn v2_enabled() -> bool {
    let raw = std::env::var(MODEL_CONFIG_V2_ENV).ok();
    let value = raw.as_deref();
    let enabled = v2_enabled_from(value);
    if value.is_some_and(|value| value.trim().eq_ignore_ascii_case("shadow")) {
        // `shadow` used to be a third, report-only mode. It now means `on`;
        // the log is the seam where catalog diff reporting is emitted.
        tracing::debug!(
            "PHOENIX_MODEL_CONFIG_V2=shadow is treated as on (runtime catalog authoritative)"
        );
    }
    enabled
}

fn v2_enabled_from(value: Option<&str>) -> bool {
    // Default on. Only an explicit `off` restores the legacy path for one
    // release; `on`, `shadow` and an unset variable all use the runtime catalog.
    !value.is_some_and(|value| value.trim().eq_ignore_ascii_case("off"))
}

/// Locates the generated catalog: the env override first, then the path under
/// the current directory / executable ancestors. Missing candidates are
/// ignored so the legacy sources stay authoritative when V2 is explicitly
/// disabled or the generated file has not been produced yet.
#[must_use]
pub fn runtime_catalog_path() -> Option<PathBuf> {
    if let Some(override_path) = std::env::var_os(RUNTIME_MODEL_CATALOG_FILE_ENV)
        .filter(|value| !value.is_empty())
    {
        return Some(PathBuf::from(override_path));
    }
    for root in config_roots() {
        let candidate = root.join(RUNTIME_MODEL_CATALOG_FILE);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn config_roots() -> Vec<PathBuf> {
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
}

/// Parses a generated catalog file into the existing [`Model`] type.
///
/// The generated `config/generated/model-catalog.json` uses the editable
/// `models.toml` shape (`canonical_id`, `provider`, `upstream_name`,
/// `cost_per_million`, ...); the legacy `schemaVersion: 1` envelope is still
/// accepted so existing fixtures/fallbacks keep working. Wire details that the
/// generated catalog deliberately omits (`api`, `baseUrl`, `compat`, headers)
/// are borrowed from the compiled transport templates. Invalid entries are
/// skipped; an unreadable/oversized/malformed file yields `None`, which makes
/// callers fall back to the legacy cache/bundled sources.
#[must_use]
pub fn load_runtime_models_from_path(path: &Path) -> Option<Vec<Model>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > MAX_RUNTIME_CATALOG_BYTES {
        return None;
    }
    let raw: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if raw.get("schemaVersion").is_some() {
        let catalog =
            crate::model_catalog::schema::parse_model_catalog(&raw, InvalidEntries::SkipInvalid)
                .ok()?;
        return Some(catalog.models);
    }
    models_from_generated_json(&raw)
}

fn numeric(value: &serde_json::Value, key: &str) -> f64 {
    value
        .get(key)
        .and_then(serde_json::Value::as_f64)
        .unwrap_or_default()
}

/// Adapter from the generated (TOML-derived) catalog schema to the client's
/// `Model`. This is deliberately local: the planned `ResolvedCatalog` in
/// `phoenix-model-config` is the typed authority, and this function only maps
/// its JSON serialization onto the pre-existing client type.
///
/// COMPATIBILITY RISK: if the generator renames a field, update this one
/// adapter; do not introduce a second model catalog type here.
#[must_use]
pub fn models_from_generated_json(raw: &serde_json::Value) -> Option<Vec<Model>> {
    let entries = raw.get("models")?.as_array()?;
    if entries.is_empty() {
        return None;
    }
    let compiled = compiled_models();
    let mut models = Vec::with_capacity(entries.len());
    for entry in entries {
        let text = |key: &str| entry.get(key).and_then(serde_json::Value::as_str);
        let (Some(id), Some(provider)) = (text("canonical_id"), text("provider")) else {
            continue;
        };
        if entry.get("enabled").and_then(serde_json::Value::as_bool) == Some(false) {
            continue;
        }
        // Prefer the same provider's transport over an id-only match: e.g.
        // "openai/gpt-4o-mini" exists under both "openrouter" (generated) and
        // "phoenix-inference" (compiled), and their endpoints differ.
        let template = compiled
            .iter()
            .find(|model| model.provider == provider && model.id == id)
            .or_else(|| compiled.iter().find(|model| model.provider == provider))
            .or_else(|| compiled.iter().find(|model| model.id == id));
        let tags = entry
            .get("tags")
            .and_then(serde_json::Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let null_cost = serde_json::Value::Null;
        let cost = entry.get("cost_per_million").unwrap_or(&null_cost);
        let input = numeric(cost, "input");
        let output = numeric(cost, "output");
        if !input.is_finite() || input < 0.0 || !output.is_finite() || output < 0.0 {
            continue;
        }
        let vision = tags.iter().any(|tag| *tag == "vision")
            || template.is_some_and(|model| {
                model
                    .input
                    .iter()
                    .any(|mode| matches!(mode, ModelInput::Image))
            });
        models.push(Model {
            id: id.to_string(),
            name: text("display_name")
                .or_else(|| text("upstream_name"))
                .unwrap_or(id)
                .to_string(),
            api: template.map_or_else(|| "openai-completions".to_string(), |m| m.api.clone()),
            provider: provider.to_string(),
            base_url: template.map_or_else(String::new, |m| m.base_url.clone()),
            reasoning: template.is_some_and(|m| m.reasoning)
                || tags.iter().any(|tag| *tag == "reasoning"),
            thinking_level_map: template.and_then(|m| m.thinking_level_map.clone()),
            input: if vision {
                vec![ModelInput::Text, ModelInput::Image]
            } else {
                vec![ModelInput::Text]
            },
            cost: ModelCost {
                input: JsNumber::from(input),
                output: JsNumber::from(output),
                cache_read: JsNumber::from(numeric(cost, "cache_read")),
                cache_write: JsNumber::from(numeric(cost, "cache_write")),
            },
            context_window: entry
                .get("context_window")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1),
            max_tokens: entry
                .get("max_output_tokens")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1),
            max_tokens_explicit: false,
            featured: None,
            headers: template.and_then(|m| m.headers.clone()),
            compat: template.and_then(|m| m.compat.clone()),
        });
    }
    (!models.is_empty()).then_some(models)
}

/// Runtime-editable catalog snapshot. Enabled by default; only an explicit
/// `PHOENIX_MODEL_CONFIG_V2=off` keeps the legacy path. A missing or damaged
/// file returns `None`, which is the last-good/legacy fallback signal.
#[must_use]
pub fn runtime_models() -> Option<Vec<Model>> {
    runtime_models_from_path(&runtime_catalog_path()?, v2_enabled())
}

/// Flag-explicit seam for [`runtime_models`] so tests and composition roots can
/// prove both the runtime and legacy paths without touching process-global env.
#[must_use]
pub fn runtime_models_from_path(path: &Path, v2_enabled: bool) -> Option<Vec<Model>> {
    if !v2_enabled {
        return None;
    }
    load_runtime_models_from_path(path)
}

/// Legacy compiled catalog.
///
/// Deprecated as an authority by the runtime-editable architecture (plan §7
/// S3): the generator will emit an empty `baseUrl` sentinel for
/// `provider == "phoenix-inference"` (plan §2.4 Patch C/F). Until that lands,
/// this function returns the checked-in URLs unchanged; callers must resolve
/// sentinels at the catalog boundary with
/// [`crate::model_catalog::phoenix_inference::resolve_phoenix_inference_sentinels`].
#[must_use]
pub fn compiled_models() -> &'static [Model] {
    static COMPILED: LazyLock<Vec<Model>> = LazyLock::new(|| {
        let mut models: Vec<Model> = phoenix_agent_ai::models_generated::get_providers()
            .into_iter()
            .flat_map(phoenix_agent_ai::models_generated::get_models)
            .cloned()
            .collect();
        models.shrink_to_fit();
        models
    });
    &COMPILED
}

#[must_use]
pub fn compiled_transport_tuples() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut tuples: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
    let mut seen: HashSet<(&str, &str, &str)> = HashSet::new();
    for model in compiled_models() {
        if model.provider == "phoenix-inference" {
            continue;
        }
        debug_assert!(
            !model.base_url.is_empty(),
            "non-inference transport tuples must carry a resolved base URL"
        );
        if seen.insert((
            model.provider.as_str(),
            model.api.as_str(),
            model.base_url.as_str(),
        )) {
            tuples.push((
                model.provider.as_str(),
                model.api.as_str(),
                model.base_url.as_str(),
            ));
        }
    }
    tuples
}

#[must_use]
pub fn phoenix_inference_offline_entries() -> Vec<Model> {
    compiled_models()
        .iter()
        .filter(|model| {
            model.provider == "phoenix-inference"
                && !crate::model_catalog::phoenix_inference::is_private_phoenix_inference_model_id(
                    &model.id,
                )
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn runtime_paths_are_enabled_by_default_and_only_explicit_off_disables_them() {
        assert!(v2_enabled_from(None));
        assert!(v2_enabled_from(Some("")));
        assert!(v2_enabled_from(Some("on")));
        assert!(v2_enabled_from(Some(" ON ")));
        // `shadow` is an alias of `on`, not a third mode.
        assert!(v2_enabled_from(Some("shadow")));
        assert!(v2_enabled_from(Some(" SHADOW ")));
        assert!(!v2_enabled_from(Some("off")));
        assert!(!v2_enabled_from(Some(" OFF ")));
    }

    fn catalog_json(id: &str) -> String {
        json!({
            "schemaVersion": 1,
            "models": [{
                "id": id,
                "name": id,
                "api": "openai-completions",
                "provider": "anthropic",
                "baseUrl": "https://api.anthropic.com/v1",
                "reasoning": false,
                "input": ["text"],
                "cost": {"input": 1, "output": 2, "cacheRead": 0.1, "cacheWrite": 1.25},
                "contextWindow": 128_000,
                "maxTokens": 4_096,
            }],
        })
        .to_string()
    }

    #[test]
    fn loads_generated_catalog_from_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("model-catalog.json");
        std::fs::write(&path, catalog_json("runtime-model")).expect("write catalog");
        let models = load_runtime_models_from_path(&path).expect("runtime models");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "runtime-model");
    }

    #[test]
    fn loads_canonical_generated_catalog_shape() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("model-catalog.json");
        std::fs::write(
            &path,
            json!({
                "aliases": {"chat": "openai/gpt-4o-mini"},
                "models": [{
                    "canonical_id": "openai/gpt-4o-mini",
                    "provider": "openrouter",
                    "upstream_name": "openai/gpt-4o-mini",
                    "display_name": "GPT-4o mini",
                    "context_window": 128_000,
                    "max_output_tokens": 16_384,
                    "cost_per_million": {
                        "input": 0.15, "output": 0.6, "cache_read": 0.075, "cache_write": 0,
                    },
                    "tags": ["chat", "cheap"],
                    "enabled": true,
                }],
            })
            .to_string(),
        )
        .expect("write catalog");
        let models = load_runtime_models_from_path(&path).expect("canonical models");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "openai/gpt-4o-mini");
        assert_eq!(models[0].provider, "openrouter");
        assert_eq!(models[0].cost.input.as_f64(), 0.15);
        assert_eq!(models[0].cost.output.as_f64(), 0.6);
        assert!(!models[0].base_url.is_empty());
    }

    #[test]
    fn malformed_generated_catalog_falls_back_to_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("model-catalog.json");
        std::fs::write(&path, "{broken").expect("write catalog");
        assert!(load_runtime_models_from_path(&path).is_none());
        assert!(load_runtime_models_from_path(&dir.path().join("missing.json")).is_none());
    }

    #[test]
    fn runtime_models_are_on_by_default_and_off_only_when_explicitly_disabled() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("model-catalog.json");
        std::fs::write(&path, catalog_json("default-runtime-model")).expect("write catalog");

        // Default enabled path: the generated JSON wins.
        let models = runtime_models_from_path(&path, true).expect("runtime models by default");
        assert_eq!(models[0].id, "default-runtime-model");

        // Explicit off keeps the documented legacy escape hatch for one release.
        assert!(runtime_models_from_path(&path, false).is_none());

        // Damaged and absent runtime files are last-good signals, never a crash.
        std::fs::write(&path, "{broken").expect("damage catalog");
        assert!(runtime_models_from_path(&path, true).is_none());
        assert!(runtime_models_from_path(&dir.path().join("absent.json"), true).is_none());
    }
}
