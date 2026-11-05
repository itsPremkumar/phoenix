//! Capability seams: one definition, one provider, any number of consumers.
//!
//! DeepSeek Harness calls this a *seam*, and the point is that a seam has three roles, not one:
//! a **definition** names the capability and its contract version, a **provider** implements it,
//! and a **consumer** depends on it. A registry that only stores providers (a service map)
//! cannot tell you that a consumer is waiting for something nobody supplies, or that two
//! plugins are fighting over the same role.
//!
//! The rules enforced here:
//!
//! * a definition must exist before a provider or consumer can name it;
//! * exactly one plugin may provide a seam — a second provider is a conflict, not a precedence
//!   puzzle;
//! * re-providing from the same plugin is idempotent, so a retried activation is harmless;
//! * a consumer whose seam has no provider is *reported*, never silently defaulted.
//!
//! Definitions are host-owned. A plugin cannot define a seam, because a definition is the
//! contract other plugins are validated against.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::RwLock,
};

use serde::Serialize;

use crate::{is_valid_plugin_id, PluginError};

/// The seam contract version this build speaks.
pub const SEAM_SCHEMA_VERSION: u32 = 1;
/// Ceiling on declared seams.
pub const MAX_SEAMS: usize = 512;
/// Longest seam name retained.
pub const MAX_SEAM_NAME_CHARS: usize = 96;
/// Longest seam description retained.
const MAX_DESCRIPTION_CHARS: usize = 512;

/// A host-owned capability contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeamDefinition {
    pub name: String,
    pub version: u32,
    pub description: String,
}

impl SeamDefinition {
    pub fn new(name: impl Into<String>, version: u32, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version,
            description: description.into(),
        }
    }
}

/// One seam as an operator sees it: who implements it, who depends on it, whether it resolves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeamStatus {
    pub name: String,
    pub version: u32,
    pub description: String,
    pub provider: Option<String>,
    pub consumers: Vec<String>,
    /// True only when a provider exists.
    pub resolved: bool,
}

impl SeamStatus {
    /// A seam somebody consumes but nobody provides. This is the failure a bare service map
    /// hides until activation.
    pub fn is_dangling(&self) -> bool {
        !self.consumers.is_empty() && self.provider.is_none()
    }
}

/// The resolved binding of one seam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeamBinding {
    pub seam: String,
    pub version: u32,
    pub provider: String,
}

#[derive(Default)]
struct State {
    definitions: BTreeMap<String, SeamDefinition>,
    providers: BTreeMap<String, String>,
    consumers: BTreeMap<String, BTreeSet<String>>,
}

/// A host-owned seam registry.
#[derive(Default)]
pub struct SeamRegistry {
    state: RwLock<State>,
}

impl SeamRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declare a capability. Host/composition code only.
    pub fn define(&self, definition: SeamDefinition) -> Result<(), PluginError> {
        validate_seam_name(&definition.name)?;
        if definition.version != SEAM_SCHEMA_VERSION {
            return Err(PluginError::Kernel(format!(
                "seam `{}` declares contract version {}; this build speaks {SEAM_SCHEMA_VERSION}",
                definition.name, definition.version
            )));
        }
        if definition.description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(PluginError::Kernel(format!(
                "seam `{}` description is longer than {MAX_DESCRIPTION_CHARS} characters",
                definition.name
            )));
        }
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if state.definitions.contains_key(&definition.name) {
            return Err(PluginError::DuplicateSeam(definition.name));
        }
        if state.definitions.len() >= MAX_SEAMS {
            return Err(PluginError::Kernel(format!(
                "no more than {MAX_SEAMS} seams may be declared"
            )));
        }
        state
            .definitions
            .insert(definition.name.clone(), definition);
        Ok(())
    }

    /// Bind a plugin as the seam's implementation.
    pub fn provide(&self, seam: &str, plugin: &str) -> Result<(), PluginError> {
        require_plugin_id(plugin)?;
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if !state.definitions.contains_key(seam) {
            return Err(PluginError::UnknownSeam(seam.to_owned()));
        }
        match state.providers.get(seam) {
            Some(existing) if existing != plugin => Err(PluginError::DuplicateSeamProvider {
                seam: seam.to_owned(),
                plugin: plugin.to_owned(),
                existing: existing.clone(),
            }),
            Some(_) => Ok(()),
            None => {
                state.providers.insert(seam.to_owned(), plugin.to_owned());
                Ok(())
            }
        }
    }

    /// Record a plugin as depending on the seam.
    pub fn consume(&self, seam: &str, plugin: &str) -> Result<(), PluginError> {
        require_plugin_id(plugin)?;
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if !state.definitions.contains_key(seam) {
            return Err(PluginError::UnknownSeam(seam.to_owned()));
        }
        state
            .consumers
            .entry(seam.to_owned())
            .or_default()
            .insert(plugin.to_owned());
        Ok(())
    }

    /// Resolve a seam to its provider, or say precisely what is missing.
    pub fn resolve(&self, seam: &str) -> Result<SeamBinding, PluginError> {
        let state = self.state.read().unwrap_or_else(|error| error.into_inner());
        let definition = state
            .definitions
            .get(seam)
            .ok_or_else(|| PluginError::UnknownSeam(seam.to_owned()))?;
        let provider = state
            .providers
            .get(seam)
            .ok_or_else(|| PluginError::MissingSeamProvider(seam.to_owned()))?;
        Ok(SeamBinding {
            seam: seam.to_owned(),
            version: definition.version,
            provider: provider.clone(),
        })
    }

    /// Remove every role a plugin held. Returns the seams it touched.
    pub fn release_plugin(&self, plugin: &str) -> Vec<String> {
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let mut touched = BTreeSet::new();
        state.providers.retain(|seam, provider| {
            if provider == plugin {
                touched.insert(seam.clone());
                false
            } else {
                true
            }
        });
        let mut emptied = Vec::new();
        for (seam, consumers) in state.consumers.iter_mut() {
            if consumers.remove(plugin) {
                touched.insert(seam.clone());
            }
            if consumers.is_empty() {
                emptied.push(seam.clone());
            }
        }
        for seam in emptied {
            state.consumers.remove(&seam);
        }
        touched.into_iter().collect()
    }

    /// Every declared seam, in name order.
    pub fn inventory(&self) -> Vec<SeamStatus> {
        let state = self.state.read().unwrap_or_else(|error| error.into_inner());
        state
            .definitions
            .values()
            .map(|definition| {
                let provider = state.providers.get(&definition.name).cloned();
                let consumers = state
                    .consumers
                    .get(&definition.name)
                    .map(|set| set.iter().cloned().collect::<Vec<_>>())
                    .unwrap_or_default();
                SeamStatus {
                    name: definition.name.clone(),
                    version: definition.version,
                    description: definition.description.clone(),
                    resolved: provider.is_some(),
                    provider,
                    consumers,
                }
            })
            .collect()
    }

    /// Consumers waiting on a provider that does not exist.
    pub fn dangling(&self) -> Vec<SeamStatus> {
        self.inventory()
            .into_iter()
            .filter(SeamStatus::is_dangling)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.state
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .definitions
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn require_plugin_id(plugin: &str) -> Result<(), PluginError> {
    if is_valid_plugin_id(plugin) {
        Ok(())
    } else {
        Err(PluginError::InvalidManifest(format!(
            "invalid plugin id `{plugin}` in a seam registration"
        )))
    }
}

/// A seam name is a dotted lower-case capability path, e.g. `verifier` or `memory.backend`.
pub fn validate_seam_name(name: &str) -> Result<(), PluginError> {
    let valid = !name.trim().is_empty()
        && name.len() <= MAX_SEAM_NAME_CHARS
        && name.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || byte == b'-'
                        || byte == b'_'
                })
        });
    if valid {
        Ok(())
    } else {
        Err(PluginError::Kernel(format!(
            "invalid seam name `{name}`; use 1..={MAX_SEAM_NAME_CHARS} characters of lower-case ASCII, digits, `-`, `_` separated by `.`"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> SeamRegistry {
        let registry = SeamRegistry::new();
        registry
            .define(SeamDefinition::new(
                "verifier",
                1,
                "Independent check of a finished turn",
            ))
            .unwrap();
        registry
    }

    #[test]
    fn a_defined_and_provided_seam_resolves_to_its_provider() {
        let registry = registry();
        registry
            .provide("verifier", "phoenix.verify.default")
            .unwrap();
        let binding = registry.resolve("verifier").unwrap();
        assert_eq!(binding.provider, "phoenix.verify.default");
        assert_eq!(binding.version, 1);
    }

    #[test]
    fn a_duplicate_definition_is_refused() {
        let registry = registry();
        let error = registry
            .define(SeamDefinition::new("verifier", 1, "another"))
            .unwrap_err();
        assert!(matches!(error, PluginError::DuplicateSeam(seam) if seam == "verifier"));
    }

    #[test]
    fn a_second_provider_is_a_conflict_and_the_same_provider_is_idempotent() {
        let registry = registry();
        registry.provide("verifier", "a.one").unwrap();
        registry.provide("verifier", "a.one").unwrap();
        let error = registry.provide("verifier", "b.two").unwrap_err();
        assert!(
            matches!(error, PluginError::DuplicateSeamProvider { seam, existing, .. }
                if seam == "verifier" && existing == "a.one")
        );
    }

    #[test]
    fn providing_or_consuming_an_undefined_seam_is_refused() {
        let registry = registry();
        assert!(matches!(
            registry.provide("memory.backend", "a.one"),
            Err(PluginError::UnknownSeam(seam)) if seam == "memory.backend"
        ));
        assert!(matches!(
            registry.consume("memory.backend", "a.one"),
            Err(PluginError::UnknownSeam(_))
        ));
    }

    #[test]
    fn a_consumer_without_a_provider_is_reported_not_defaulted() {
        let registry = registry();
        registry.consume("verifier", "phoenix.agent").unwrap();
        assert!(matches!(
            registry.resolve("verifier"),
            Err(PluginError::MissingSeamProvider(_))
        ));
        let dangling = registry.dangling();
        assert_eq!(dangling.len(), 1);
        assert_eq!(dangling[0].consumers, vec!["phoenix.agent".to_owned()]);
        assert!(!dangling[0].resolved);
    }

    #[test]
    fn releasing_a_plugin_removes_both_roles() {
        let registry = registry();
        registry.provide("verifier", "a.one").unwrap();
        registry.consume("verifier", "a.one").unwrap();
        registry.consume("verifier", "b.two").unwrap();

        let touched = registry.release_plugin("a.one");
        assert_eq!(touched, vec!["verifier".to_owned()]);
        let status = &registry.inventory()[0];
        assert!(status.provider.is_none());
        assert_eq!(status.consumers, vec!["b.two".to_owned()]);

        // The remaining consumer is now dangling.
        assert!(status.is_dangling());
        assert!(registry.resolve("verifier").is_err());
    }

    #[test]
    fn the_inventory_is_deterministic_and_counts_consumers() {
        let registry = registry();
        registry
            .define(SeamDefinition::new("memory.backend", 1, "Durable memory"))
            .unwrap();
        registry
            .provide("memory.backend", "phoenix.memory.surreal")
            .unwrap();
        registry.consume("memory.backend", "phoenix.agent").unwrap();
        registry.consume("memory.backend", "phoenix.api").unwrap();
        registry.consume("verifier", "phoenix.agent").unwrap();

        let inventory = registry.inventory();
        assert_eq!(inventory.len(), 2);
        assert_eq!(inventory[0].name, "memory.backend");
        assert_eq!(
            inventory[0].consumers,
            vec!["phoenix.agent".to_owned(), "phoenix.api".to_owned()]
        );
        assert_eq!(inventory[1].name, "verifier");
        assert!(inventory[1].is_dangling());
    }

    #[test]
    fn malformed_seam_names_and_plugins_are_refused() {
        let registry = SeamRegistry::new();
        for name in ["", "Verifier", "a..b", "a/b", "a b"] {
            assert!(validate_seam_name(name).is_err(), "{name}");
            assert!(registry.define(SeamDefinition::new(name, 1, "x")).is_err());
        }
        assert!(validate_seam_name("memory.backend").is_ok());
        registry
            .define(SeamDefinition::new("verifier", 1, "x"))
            .unwrap();
        assert!(registry.provide("verifier", "../etc").is_err());
    }

    #[test]
    fn an_unsupported_contract_version_is_refused() {
        let registry = SeamRegistry::new();
        let error = registry
            .define(SeamDefinition::new("verifier", 99, "x"))
            .unwrap_err();
        assert!(
            matches!(error, PluginError::Kernel(message) if message.contains("contract version"))
        );
    }
}
