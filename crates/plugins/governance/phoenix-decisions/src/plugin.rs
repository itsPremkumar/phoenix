//! Phoenix Exact-Decision Reuse Plugin (`phoenix.decisions`).

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DecisionCacheSettings {
    #[serde(default)]
    pub mode: crate::DecisionMode,
    #[serde(default = "cache_capacity")]
    pub capacity: usize,
}
fn cache_capacity() -> usize {
    crate::DEFAULT_CAPACITY
}
impl Default for DecisionCacheSettings {
    fn default() -> Self {
        Self {
            mode: crate::DecisionMode::Shadow,
            capacity: cache_capacity(),
        }
    }
}

/// The lifecycle-managed exact-decision ring. Keys must include an owner/scope
/// and a complete trustworthy fingerprint; it is never a policy authority.
pub struct DecisionCacheService {
    cache: Mutex<crate::DecisionCache>,
    active: AtomicBool,
}

impl Default for DecisionCacheService {
    fn default() -> Self {
        Self {
            cache: Mutex::new(crate::DecisionCache::default()),
            active: AtomicBool::new(false),
        }
    }
}

impl DecisionCacheService {
    pub fn resolve<T: Serialize + serde::de::DeserializeOwned>(
        &self,
        scope: &str,
        operation: &str,
        arguments: &serde_json::Value,
        fingerprint: &str,
        work: impl FnOnce() -> T,
    ) -> Result<T, String> {
        if !self.active.load(Ordering::Acquire) {
            return Err("exact-decision provider is not active".into());
        }
        if scope.is_empty() || fingerprint.is_empty() {
            return Err(
                "exact-decision reuse requires explicit scope and input fingerprint".into(),
            );
        }
        let key = crate::DecisionKey::derive(
            operation,
            &serde_json::json!({"scope":scope,"arguments":arguments}),
            fingerprint,
        );
        let lookup = self
            .cache
            .lock()
            .map_err(|_| "decision cache lock poisoned".to_string())?
            .lookup(&key);
        if let crate::Lookup::Serve(decision) = lookup {
            return serde_json::from_str(&decision.output)
                .map_err(|_| "cached decision has an incompatible schema".into());
        }
        let result = work();
        let output = serde_json::to_string(&result)
            .map_err(|_| "decision serialization failed".to_string())?;
        self.cache
            .lock()
            .map_err(|_| "decision cache lock poisoned".to_string())?
            .store(key, &output, false, 0);
        Ok(result)
    }

    pub fn stats(&self) -> Result<crate::DecisionStats, String> {
        self.cache
            .lock()
            .map(|cache| cache.stats())
            .map_err(|_| "decision cache lock poisoned".into())
    }
}

pub struct DecisionsPlugin {
    manifest: PluginManifest,
    service: Arc<DecisionCacheService>,
}

impl Default for DecisionsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl DecisionsPlugin {
    pub const ID: &'static str = "phoenix.decisions";
    pub const SERVICE: &'static str = "phoenix.decisions.cache.service";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("caching", "decisions"));
        manifest
            .capabilities
            .extend(["decisions.cache".into(), "decisions.fingerprint".into()]);
        manifest.requested_permissions.insert("cache.access".into());
        manifest
            .requested_permissions
            .insert("services.register".into());

        Self {
            manifest,
            service: Arc::new(DecisionCacheService::default()),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for DecisionsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &serde_json::Value) -> Result<(), String> {
        let settings: DecisionCacheSettings = serde_json::from_value(if settings.is_null() {
            serde_json::json!({})
        } else {
            settings.clone()
        })
        .map_err(|_| "invalid decision cache settings".to_string())?;
        if !(1..=8192).contains(&settings.capacity) {
            return Err("decision cache capacity must be in 1..=8192".into());
        }
        Ok(())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        self.validate_settings(context.settings())?;
        let settings: DecisionCacheSettings =
            serde_json::from_value(if context.settings().is_null() {
                serde_json::json!({})
            } else {
                context.settings().clone()
            })
            .map_err(|_| "invalid decision cache settings".to_string())?;
        *self
            .service
            .cache
            .lock()
            .map_err(|_| "decision cache lock poisoned".to_string())? =
            crate::DecisionCache::new(settings.mode, settings.capacity);
        context
            .register_service(Self::SERVICE, self.service.clone())
            .map_err(|error| error.to_string())?;
        self.service.active.store(true, Ordering::Release);
        tracing::info!(plugin = Self::ID, "Decisions plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        self.service.active.store(false, Ordering::Release);
        self.service
            .cache
            .lock()
            .map_err(|_| "decision cache lock poisoned".to_string())?
            .clear();
        tracing::info!(plugin = Self::ID, "Decisions plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_reuse_ring_separates_owners_and_changed_fingerprints() {
        let service = DecisionCacheService {
            cache: Mutex::new(crate::DecisionCache::new(crate::DecisionMode::Live, 16)),
            active: AtomicBool::new(true),
        };
        let arguments = serde_json::json!({"kind":"gate"});
        assert_eq!(
            service
                .resolve(
                    "alice/project-one",
                    "gate",
                    &arguments,
                    "policy-one",
                    || 1u8
                )
                .unwrap(),
            1
        );
        assert_eq!(
            service
                .resolve(
                    "alice/project-one",
                    "gate",
                    &arguments,
                    "policy-one",
                    || 2u8
                )
                .unwrap(),
            1
        );
        assert_eq!(
            service
                .resolve("bob/project-one", "gate", &arguments, "policy-one", || 2u8)
                .unwrap(),
            2
        );
        assert_eq!(
            service
                .resolve(
                    "alice/project-one",
                    "gate",
                    &arguments,
                    "policy-two",
                    || 3u8
                )
                .unwrap(),
            3
        );
        assert_eq!(service.stats().unwrap().served, 1);
        service.active.store(false, Ordering::Release);
        assert!(service
            .resolve(
                "alice/project-one",
                "gate",
                &arguments,
                "policy-one",
                || 4u8
            )
            .is_err());
    }

    #[test]
    fn cache_settings_are_defaulted_and_cannot_smuggle_authority() {
        let plugin = DecisionsPlugin::new();
        plugin.validate_settings(&serde_json::json!({})).unwrap();
        assert!(plugin
            .validate_settings(&serde_json::json!({"capacity":0}))
            .is_err());
        assert!(plugin
            .validate_settings(&serde_json::json!({"grants":["merge"]}))
            .is_err());
    }
}
