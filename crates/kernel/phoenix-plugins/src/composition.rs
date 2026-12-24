use std::collections::BTreeMap;

use serde::Serialize;

use crate::{plan_activation, PluginActivation, PluginError, PluginManifest, PluginState};
pub use phoenix_plugin_sdk::{
    PluginBundle, PluginComposition, PluginPatch, PluginProfile, COMPOSITION_SCHEMA_VERSION,
};

#[derive(Clone, Debug)]
pub struct CompiledComposition {
    pub profile_id: Option<String>,
    pub activation: BTreeMap<String, PluginActivation>,
    pub activation_order: Vec<String>,
    pub layers: Vec<String>,
    manifests: Vec<PluginManifest>,
}

#[derive(Debug, Serialize)]
pub struct CompositionInspection {
    pub profile_id: Option<String>,
    pub activation_order: Vec<String>,
    pub layers: Vec<String>,
    pub plugins: Vec<CompositionEntry>,
}

#[derive(Debug, Serialize)]
pub struct CompositionEntry {
    pub id: String,
    pub version: String,
    pub state: PluginState,
    pub order: i32,
    pub dependencies: Vec<String>,
    pub requested_permissions: Vec<String>,
    pub granted_permissions: Vec<String>,
    pub accessible_services: Vec<String>,
    pub has_settings: bool,
}

impl CompiledComposition {
    #[must_use]
    pub fn inspection(&self) -> CompositionInspection {
        let plugins = self
            .manifests
            .iter()
            .map(|manifest| {
                let activation = self
                    .activation
                    .get(&manifest.id)
                    .cloned()
                    .unwrap_or_default();
                CompositionEntry {
                    id: manifest.id.clone(),
                    version: manifest.version.clone(),
                    state: if activation.enabled {
                        PluginState::Stopped
                    } else {
                        PluginState::Disabled
                    },
                    order: activation.order,
                    dependencies: manifest.dependencies.clone(),
                    requested_permissions: manifest.requested_permissions.iter().cloned().collect(),
                    granted_permissions: activation.grants.iter().cloned().collect(),
                    accessible_services: activation.accessible_services.iter().cloned().collect(),
                    has_settings: activation
                        .settings
                        .as_object()
                        .is_none_or(|settings| !settings.is_empty()),
                }
            })
            .collect();
        CompositionInspection {
            profile_id: self.profile_id.clone(),
            activation_order: self.activation_order.clone(),
            layers: self.layers.clone(),
            plugins,
        }
    }
}

/// Compile the layered composition into concrete activations.
///
/// # Errors
///
/// Returns [`PluginError`] when the composition is invalid, references an
/// unknown bundle or plugin, a required plugin is disabled, or the activation
/// order cannot be planned.
pub fn compile_composition(
    manifests: &[PluginManifest],
    defaults: &BTreeMap<String, PluginActivation>,
    operator: &BTreeMap<String, PluginActivation>,
    composition: &PluginComposition,
) -> Result<CompiledComposition, PluginError> {
    composition.validate()?;
    let catalog = manifests
        .iter()
        .map(|manifest| (manifest.id.as_str(), manifest))
        .collect::<BTreeMap<_, _>>();
    let bundles = composition
        .bundles
        .iter()
        .map(|bundle| (bundle.id.as_str(), bundle))
        .collect::<BTreeMap<_, _>>();
    let mut activation = defaults.clone();
    let mut layers = vec!["defaults".into()];
    if let Some(profile) = &composition.profile {
        for id in &profile.bundles {
            let bundle = bundles
                .get(id.as_str())
                .ok_or_else(|| PluginError::InvalidComposition(format!("unknown bundle `{id}`")))?;
            apply_patches(&mut activation, &catalog, &bundle.patches)?;
            layers.push(format!("bundle:{id}"));
        }
        apply_patches(&mut activation, &catalog, &profile.overrides)?;
        layers.push(format!("profile:{}", profile.id));
    }
    activation.extend(operator.clone());
    layers.push("operator".into());
    apply_patches(&mut activation, &catalog, &composition.overlays)?;
    if !composition.overlays.is_empty() {
        layers.push("invocation".into());
    }
    if let Some(profile) = &composition.profile {
        for id in &profile.required {
            if !catalog.contains_key(id.as_str())
                || activation.get(id).is_some_and(|config| !config.enabled)
            {
                return Err(PluginError::MissingDependency {
                    plugin: format!("profile.{}", profile.id),
                    dependency: id.clone(),
                });
            }
        }
    }
    let activation_order = plan_activation(manifests, &activation)?;
    let mut manifests = manifests.to_vec();
    manifests.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(CompiledComposition {
        profile_id: composition
            .profile
            .as_ref()
            .map(|profile| profile.id.clone()),
        activation,
        activation_order,
        layers,
        manifests,
    })
}

fn apply_patches(
    activation: &mut BTreeMap<String, PluginActivation>,
    catalog: &BTreeMap<&str, &PluginManifest>,
    patches: &[PluginPatch],
) -> Result<(), PluginError> {
    for patch in patches {
        if !catalog.contains_key(patch.id()) {
            return Err(PluginError::UnknownPluginConfiguration(patch.id().into()));
        }
        let entry = activation.entry(patch.id().into()).or_default();
        match patch {
            PluginPatch::Enable { .. } => entry.enabled = true,
            PluginPatch::Disable { .. } => entry.enabled = false,
            PluginPatch::ReplaceSettings { settings, .. } => entry.settings = settings.clone(),
            PluginPatch::SetOrder { order, .. } => entry.order = *order,
        }
    }
    Ok(())
}
