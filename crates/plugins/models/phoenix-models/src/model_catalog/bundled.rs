use std::path::{Path, PathBuf};

use crate::model_catalog::pinning::{pin_catalog_models, PinnedTemplates};
use crate::model_catalog::phoenix_inference::is_private_phoenix_inference_model_id;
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

#[must_use]
pub fn load_bundled_models(asset: &str, templates: &PinnedTemplates) -> Option<Vec<Model>> {
    let payload: serde_json::Value = serde_json::from_str(asset).ok()?;
    let catalog = parse_model_catalog(&payload, InvalidEntries::Reject).ok()?;
    let mut models = pin_catalog_models(catalog.models.clone(), templates).ok()?;
    for model in catalog.models {
        if model.provider != "phoenix-inference"
            || model.api != "openai-completions"
            || model.base_url.as_str()
                != crate::model_catalog::phoenix_inference::phoenix_inference_base_url().as_str()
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

    #[test]
    fn from_dir_reads_assets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PACKAGED_MCP_CATALOG_FILE), "{}").unwrap();
        let assets = BundledAssets::from_dir(dir.path());
        assert!(assets.read_mcp_services().is_some());
        assert!(assets.read_models().is_none());
        assert_eq!(assets.dir(), dir.path());
    }
}
