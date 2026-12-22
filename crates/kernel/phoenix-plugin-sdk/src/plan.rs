use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{validate_manifest, PluginActivation, PluginError, PluginManifest};

/// # Errors
///
/// Returns an error when the catalog is too large, a manifest is invalid, a
/// dependency is missing, or the dependency graph has a cycle.
pub fn plan_activation(
    manifests: &[PluginManifest],
    configuration: &BTreeMap<String, PluginActivation>,
) -> Result<Vec<String>, PluginError> {
    if manifests.len() > 4096 {
        return Err(PluginError::InvalidManifest(
            "plugin catalog exceeds 4096 entries".into(),
        ));
    }
    let mut declared = BTreeMap::new();
    for manifest in manifests {
        validate_manifest(manifest)?;
        if declared.insert(manifest.id.clone(), manifest).is_some() {
            return Err(PluginError::DuplicatePlugin(manifest.id.clone()));
        }
    }
    if let Some(id) = configuration.keys().find(|id| !declared.contains_key(*id)) {
        return Err(PluginError::UnknownPluginConfiguration(id.clone()));
    }
    let enabled = declared
        .keys()
        .filter(|id| {
            configuration
                .get(*id)
                .is_none_or(|activation| activation.enabled)
        })
        .cloned()
        .collect::<BTreeSet<_>>();
    for id in &enabled {
        let Some(manifest) = declared.get(id) else {
            continue;
        };
        for dependency in &manifest.dependencies {
            if !enabled.contains(dependency) {
                return Err(PluginError::MissingDependency {
                    plugin: id.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
        for permission in &manifest.requested_permissions {
            if !configuration
                .get(id)
                .is_some_and(|activation| activation.grants.contains(permission))
            {
                return Err(PluginError::PermissionDenied {
                    plugin: id.clone(),
                    permission: permission.clone(),
                });
            }
        }
    }
    let mut candidates = enabled.into_iter().collect::<Vec<_>>();
    candidates.sort_by_key(|id| {
        (
            configuration
                .get(id)
                .map_or(0, |activation| activation.order),
            id.clone(),
        )
    });
    let mut marks = HashMap::<String, u8>::new();
    let mut output = Vec::new();
    for candidate in candidates {
        let mut stack = vec![(candidate, false)];
        while let Some((id, exiting)) = stack.pop() {
            if exiting {
                marks.insert(id.clone(), 2);
                output.push(id);
                continue;
            }
            match marks.get(&id) {
                Some(2) => continue,
                Some(1) => return Err(PluginError::DependencyCycle(id)),
                _ => {}
            }
            marks.insert(id.clone(), 1);
            stack.push((id.clone(), true));
            let Some(manifest) = declared.get(&id) else {
                continue;
            };
            let mut dependencies = manifest.dependencies.clone();
            dependencies.sort();
            for dependency in dependencies.into_iter().rev() {
                stack.push((dependency, false));
            }
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_dependency_chains_do_not_recurse_on_the_native_stack() {
        let manifests = (0..2000)
            .map(|index| {
                let mut manifest = PluginManifest::new(format!("plugin.{index}"), "1.0.0");
                if index > 0 {
                    manifest.dependencies.push(format!("plugin.{}", index - 1));
                }
                manifest
            })
            .collect::<Vec<_>>();
        let order = plan_activation(&manifests, &BTreeMap::new()).unwrap();
        assert_eq!(order.len(), 2000);
        assert_eq!(order[0], "plugin.0");
        assert_eq!(order.last().unwrap(), "plugin.1999");
    }

    #[test]
    fn cycles_and_disabled_dependencies_are_explicit_errors() {
        let mut a = PluginManifest::new("a", "1.0.0");
        let mut b = PluginManifest::new("b", "1.0.0");
        a.dependencies.push("b".into());
        b.dependencies.push("a".into());
        assert!(matches!(
            plan_activation(&[a.clone(), b.clone()], &BTreeMap::new()),
            Err(PluginError::DependencyCycle(_))
        ));
        b.dependencies.clear();
        let configuration = BTreeMap::from([(
            "b".into(),
            PluginActivation {
                enabled: false,
                ..Default::default()
            },
        )]);
        assert!(matches!(
            plan_activation(&[a, b], &configuration),
            Err(PluginError::MissingDependency { .. })
        ));
    }
}
