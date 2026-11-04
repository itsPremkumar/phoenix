//! Declarative composition data. Patches cannot grant permissions or execute code.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{is_valid_plugin_id, PluginError};

pub const COMPOSITION_SCHEMA_VERSION: u32 = 1;
const MAX_PATCHES: usize = 2048;
const MAX_BUNDLES: usize = 64;
const MAX_SETTINGS_BYTES: usize = 64 * 1024;

fn schema_version() -> u32 {
    COMPOSITION_SCHEMA_VERSION
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginComposition {
    pub profile: Option<PluginProfile>,
    pub bundles: Vec<PluginBundle>,
    /// Final invocation overlays; these still cannot alter grants or service access.
    pub overlays: Vec<PluginPatch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginProfile {
    #[serde(default = "schema_version")]
    pub schema_version: u32,
    pub id: String,
    #[serde(default)]
    pub bundles: Vec<String>,
    #[serde(default)]
    pub overrides: Vec<PluginPatch>,
    #[serde(default)]
    pub required: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginBundle {
    #[serde(default = "schema_version")]
    pub schema_version: u32,
    pub id: String,
    #[serde(default)]
    pub patches: Vec<PluginPatch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginPatch {
    Enable { id: String },
    Disable { id: String },
    ReplaceSettings { id: String, settings: Value },
    SetOrder { id: String, order: i32 },
}

impl PluginPatch {
    pub fn id(&self) -> &str {
        match self {
            Self::Enable { id }
            | Self::Disable { id }
            | Self::ReplaceSettings { id, .. }
            | Self::SetOrder { id, .. } => id,
        }
    }

    fn validate(&self) -> Result<(), PluginError> {
        validate_id(self.id(), "patch target")?;
        if let Self::ReplaceSettings { settings, .. } = self {
            if !settings.is_object()
                || serde_json::to_vec(settings)
                    .map_or(true, |bytes| bytes.len() > MAX_SETTINGS_BYTES)
            {
                return Err(invalid(
                    "replacement settings must be an object no larger than 64 KiB",
                ));
            }
        }
        Ok(())
    }
}

impl PluginComposition {
    /// Structural preflight needs no factory, provider, secret, or database access.
    pub fn validate(&self) -> Result<(), PluginError> {
        if self.bundles.len() > MAX_BUNDLES {
            return Err(invalid("too many bundles"));
        }
        let mut bundle_ids = BTreeSet::new();
        let mut patch_count = self.overlays.len();
        for bundle in &self.bundles {
            validate_version(bundle.schema_version)?;
            validate_id(&bundle.id, "bundle")?;
            if !bundle_ids.insert(&bundle.id) {
                return Err(invalid(format!("duplicate bundle `{}`", bundle.id)));
            }
            patch_count = patch_count.saturating_add(bundle.patches.len());
            for patch in &bundle.patches {
                patch.validate()?;
            }
        }
        if let Some(profile) = &self.profile {
            validate_version(profile.schema_version)?;
            validate_id(&profile.id, "profile")?;
            if profile.bundles.len() > MAX_BUNDLES {
                return Err(invalid("too many selected bundles"));
            }
            let mut selected = BTreeSet::new();
            for bundle in &profile.bundles {
                validate_id(bundle, "selected bundle")?;
                if !selected.insert(bundle) {
                    return Err(invalid(format!("duplicate selected bundle `{bundle}`")));
                }
            }
            let mut required = BTreeSet::new();
            for id in &profile.required {
                validate_id(id, "required plugin")?;
                if !required.insert(id) {
                    return Err(invalid(format!("duplicate required plugin `{id}`")));
                }
            }
            patch_count = patch_count.saturating_add(profile.overrides.len());
            for patch in &profile.overrides {
                patch.validate()?;
            }
        }
        if patch_count > MAX_PATCHES {
            return Err(invalid("too many composition patches"));
        }
        for patch in &self.overlays {
            patch.validate()?;
        }
        Ok(())
    }
}

fn validate_version(version: u32) -> Result<(), PluginError> {
    if version == COMPOSITION_SCHEMA_VERSION {
        Ok(())
    } else {
        Err(invalid(format!(
            "unsupported composition schema version {version}"
        )))
    }
}

fn validate_id(id: &str, kind: &str) -> Result<(), PluginError> {
    if is_valid_plugin_id(id) {
        Ok(())
    } else {
        Err(invalid(format!("invalid {kind} id `{id}`")))
    }
}

fn invalid(message: impl Into<String>) -> PluginError {
    PluginError::InvalidComposition(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_composition_preserves_legacy_behavior() {
        let composition: PluginComposition = toml::from_str("").unwrap();
        assert_eq!(composition, PluginComposition::default());
        composition.validate().unwrap();
    }

    #[test]
    fn profile_and_bundle_toml_parse_without_code_or_grants() {
        let composition: PluginComposition = toml::from_str(
            r#"
            [profile]
            id = "coding"
            bundles = ["core"]
            required = ["phoenix.tools.filesystem"]
            [[bundles]]
            id = "core"
            [[bundles.patches]]
            id = "phoenix.tools.filesystem"
            operation = "replace_settings"
            [bundles.patches.settings]
            max_bytes = 4096
        "#,
        )
        .unwrap();
        composition.validate().unwrap();
        assert_eq!(composition.profile.unwrap().id, "coding");
    }

    #[test]
    fn patches_cannot_smuggle_grants_or_service_access() {
        for field in ["grants", "accessible_services", "factory", "command"] {
            let patch = format!("id = 'plugin'\noperation = 'enable'\n{field} = ['everything']\n");
            assert!(toml::from_str::<PluginPatch>(&patch).is_err(), "{field}");
        }
    }

    #[test]
    fn unsupported_versions_and_duplicate_bundles_fail() {
        let mut composition = PluginComposition {
            bundles: vec![PluginBundle {
                schema_version: 99,
                id: "core".into(),
                patches: Vec::new(),
            }],
            ..Default::default()
        };
        assert!(composition.validate().is_err());
        composition.bundles[0].schema_version = 1;
        composition.bundles.push(composition.bundles[0].clone());
        assert!(composition.validate().is_err());
    }
}
