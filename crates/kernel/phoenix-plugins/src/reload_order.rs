//! Deterministic dependency ordering for plugin reloads.
//!
//! Reloading a plugin tree must stop and start plugins in an order that
//! respects their manifests' dependencies. [`dependency_order`] is the pure
//! graph function used by the reload machinery: it is deterministic (ties
//! break lexicographically), tolerates dependencies that are not installed,
//! and reports cycles instead of looping.

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

/// Why a dependency order could not be produced.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OrderError {
    /// The dependency graph has a cycle; the payload is the lexicographically
    /// smallest blocked plugin id.
    #[error("the plugin dependency graph has a cycle through `{0}`")]
    Cycle(String),
}

/// Orders `ids` so that every plugin comes after the plugins it depends on.
///
/// Each id appears exactly once, even if `ids` repeats it. Dependencies that
/// are not present in `ids` are ignored (they are not part of this reload).
/// Among plugins that are ready at the same time, the lexicographically
/// smallest is emitted first, so the result is deterministic.
///
/// # Errors
///
/// Returns [`OrderError::Cycle`] with the lexicographically smallest blocked
/// plugin id when the dependency graph contains a cycle.
pub fn dependency_order(
    ids: &[String],
    dependencies: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<String>, OrderError> {
    let unique: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let mut in_degree: BTreeMap<String, usize> =
        unique.iter().map(|id| ((*id).to_owned(), 0)).collect();
    let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in &unique {
        let Some(plugin_dependencies) = dependencies.get(*id) else {
            continue;
        };
        for dependency in plugin_dependencies {
            if !unique.contains(dependency.as_str()) {
                continue;
            }
            let first_edge = dependents
                .entry(dependency.clone())
                .or_default()
                .insert((*id).to_owned());
            if first_edge {
                if let Some(degree) = in_degree.get_mut(*id) {
                    *degree += 1;
                }
            }
        }
    }

    let mut ready: BTreeSet<String> = in_degree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut ordered = Vec::with_capacity(unique.len());
    while let Some(next) = ready.pop_first() {
        if let Some(children) = dependents.get(&next) {
            for child in children {
                if let Some(degree) = in_degree.get_mut(child) {
                    *degree -= 1;
                    if *degree == 0 {
                        ready.insert(child.clone());
                    }
                }
            }
        }
        ordered.push(next);
    }

    // Every id that was not emitted still has an unsatisfied edge, so the
    // first one in key order is the smallest plugin blocked by a cycle.
    match in_degree.iter().find(|(_, degree)| **degree > 0) {
        Some((id, _)) => Err(OrderError::Cycle(id.clone())),
        None => Ok(ordered),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_chain_orders_dependencies_first() {
        let ids = vec!["c".to_string(), "b".to_string(), "a".to_string()];
        let dependencies = BTreeMap::from([
            ("b".to_string(), vec!["a".to_string()]),
            ("c".to_string(), vec!["b".to_string()]),
        ]);
        assert_eq!(
            dependency_order(&ids, &dependencies),
            Ok(vec!["a".into(), "b".into(), "c".into()])
        );
    }

    #[test]
    fn unknown_dependencies_are_ignored() {
        let ids = vec!["a".to_string()];
        let dependencies = BTreeMap::from([("a".to_string(), vec!["not-installed".to_string()])]);
        assert_eq!(dependency_order(&ids, &dependencies), Ok(vec!["a".into()]));
    }

    #[test]
    fn a_cycle_is_reported_with_a_member() {
        let ids = vec!["a".to_string(), "b".to_string()];
        let dependencies = BTreeMap::from([
            ("a".to_string(), vec!["b".to_string()]),
            ("b".to_string(), vec!["a".to_string()]),
        ]);
        assert_eq!(
            dependency_order(&ids, &dependencies),
            Err(OrderError::Cycle("a".into()))
        );
    }

    #[test]
    fn ties_are_lexicographic() {
        let ids = vec!["z".to_string(), "a".to_string()];
        assert_eq!(
            dependency_order(&ids, &BTreeMap::new()),
            Ok(vec!["a".into(), "z".into()])
        );
    }
}
