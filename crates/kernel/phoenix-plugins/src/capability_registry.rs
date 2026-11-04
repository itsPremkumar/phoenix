//! The capability registry.
//!
//! Several things in Phoenix are *providers*: the model providers, the memory providers, the
//! web-search providers, the image generators, the speech tools, the context engines. Each
//! one has the same shape ΓÇö a named implementation, a way to ask whether it is available, and
//! a way to use it ΓÇö and each one is selected the same way.
//!
//! A registry is that shape, made generic. The point is not the genericity; it is that the
//! *selection rule* is written once:
//!
//! - a provider is selected by name, and an unknown name is an error;
//! - an explicit selection wins even when the provider is unavailable, so the operator
//!   learns *why* it did not work instead of silently getting a different one;
//! - a selection that names nothing falls back to the first available provider, in
//!   registration order, so the answer is predictable.

use std::collections::BTreeMap;
use std::sync::Arc;

use thiserror::Error;

/// A provider failure.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RegistryError {
    #[error("no provider is registered for `{0}`")]
    Unknown(String),
    #[error("the provider `{name}` is not available: {reason}")]
    Unavailable { name: String, reason: String },
    #[error("no provider is available")]
    NoneAvailable,
}

/// Something the registry can hold.
pub trait Provider: Send + Sync {
    /// The provider's name.
    fn name(&self) -> &str;

    /// Whether the provider can be used right now.
    ///
    /// The reason matters: a provider that is not available says *why*, so an operator who
    /// selected it is told what is missing rather than being silently given another one.
    fn availability(&self) -> Result<(), String> {
        Ok(())
    }
}

/// A registry of providers.
#[derive(Clone)]
pub struct CapabilityRegistry<T: Provider> {
    providers: BTreeMap<String, Arc<T>>,
    /// The order the providers were registered in, which is the fallback order.
    order: Vec<String>,
}

impl<T: Provider> Default for CapabilityRegistry<T> {
    fn default() -> Self {
        Self {
            providers: BTreeMap::new(),
            order: Vec::new(),
        }
    }
}

impl<T: Provider> CapabilityRegistry<T> {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a provider.
    ///
    /// A provider of the same name replaces the earlier one, keeping its place in the
    /// fallback order.
    pub fn register(&mut self, provider: Arc<T>) {
        let name = provider.name().to_string();
        if !self.order.contains(&name) {
            self.order.push(name.clone());
        }
        self.providers.insert(name, provider);
    }

    /// The registered names, in registration order.
    pub fn names(&self) -> Vec<String> {
        self.order.clone()
    }

    /// The number of registered providers.
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    /// Whether nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    /// The provider with a name.
    pub fn get(&self, name: &str) -> Option<&Arc<T>> {
        self.providers.get(name)
    }

    /// The provider to use.
    ///
    /// A named selection is honoured even when the provider is unavailable, and the reason
    /// is reported. A selection that names nothing falls back to the first available
    /// provider in registration order.
    pub fn select(&self, name: Option<&str>) -> Result<&Arc<T>, RegistryError> {
        if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
            let Some(provider) = self.providers.get(name) else {
                return Err(RegistryError::Unknown(name.to_string()));
            };
            if let Err(reason) = provider.availability() {
                return Err(RegistryError::Unavailable {
                    name: name.to_string(),
                    reason,
                });
            }
            return Ok(provider);
        }
        for candidate in &self.order {
            let provider = &self.providers[candidate];
            if provider.availability().is_ok() {
                return Ok(provider);
            }
        }
        Err(RegistryError::NoneAvailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Named {
        name: String,
        available: bool,
        reason: String,
        used: Mutex<usize>,
    }

    impl std::fmt::Debug for Named {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Named").field("name", &self.name).finish()
        }
    }

    impl Provider for Named {
        fn name(&self) -> &str {
            &self.name
        }

        fn availability(&self) -> Result<(), String> {
            if self.available {
                Ok(())
            } else {
                Err(self.reason.clone())
            }
        }
    }

    fn provider(name: &str, available: bool) -> Arc<Named> {
        Arc::new(Named {
            name: name.to_string(),
            available,
            reason: "the key is not set".to_string(),
            used: Mutex::new(0),
        })
    }

    #[test]
    fn a_named_provider_is_selected() {
        let mut registry = CapabilityRegistry::new();
        registry.register(provider("a", true));
        registry.register(provider("b", true));
        assert_eq!(registry.select(Some("b")).unwrap().name(), "b");
    }

    #[test]
    fn an_unknown_name_is_an_error() {
        let registry = CapabilityRegistry::<Named>::new();
        let error = registry.select(Some("nope")).unwrap_err();
        assert_eq!(error, RegistryError::Unknown("nope".into()));
    }

    #[test]
    fn an_explicit_selection_of_an_unavailable_provider_reports_why() {
        let mut registry = CapabilityRegistry::new();
        registry.register(provider("a", true));
        registry.register(provider("b", false));
        let error = registry.select(Some("b")).unwrap_err();
        assert!(matches!(error, RegistryError::Unavailable { .. }));
        // The message names the provider and the reason.
        assert!(error.to_string().contains("the key is not set"));
    }

    #[test]
    fn the_first_available_provider_is_the_fallback() {
        let mut registry = CapabilityRegistry::new();
        registry.register(provider("a", false));
        registry.register(provider("b", true));
        registry.register(provider("c", true));
        assert_eq!(registry.select(None).unwrap().name(), "b");
    }

    #[test]
    fn the_fallback_order_is_the_registration_order() {
        let mut registry = CapabilityRegistry::new();
        registry.register(provider("first", true));
        registry.register(provider("second", true));
        assert_eq!(registry.select(None).unwrap().name(), "first");
    }

    #[test]
    fn an_empty_registry_has_nothing_to_offer() {
        let registry = CapabilityRegistry::<Named>::new();
        assert_eq!(
            registry.select(None).unwrap_err(),
            RegistryError::NoneAvailable
        );
    }

    #[test]
    fn a_provider_replaced_keeps_its_place() {
        let mut registry = CapabilityRegistry::new();
        registry.register(provider("a", true));
        registry.register(provider("b", true));
        registry.register(provider("a", true));
        assert_eq!(registry.names(), vec!["a".to_string(), "b".to_string()]);
        assert_eq!(registry.len(), 2);
    }
}
