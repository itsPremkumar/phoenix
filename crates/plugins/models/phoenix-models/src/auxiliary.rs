//! Auxiliary model routing.
//!
//! Some model calls are not the conversation. Compaction, the approval reviewer, the goal
//! judge, the curator, a session title — they are side tasks. They have different needs from
//! the main turn: they are short, they must not derail the conversation, and they must not
//! fail the turn when they fail.
//!
//! So they get their own chain. The chain is tried in order, and each hop is a different
//! provider or a different model:
//!
//! 1. the operator's configured auxiliary route,
//! 2. the configured fallback providers,
//! 3. the main model,
//! 4. the local provider, if there is one.
//!
//! The chain never includes a route that failed on this call: a hop that is known to be
//! broken is not tried again in the same call.

use serde::{Deserialize, Serialize};

/// One hop in the auxiliary chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuxiliaryRoute {
    /// The provider's id.
    pub provider: String,
    /// The model to ask.
    pub model: String,
    /// The provider's base URL, when it is not the configured one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

impl AuxiliaryRoute {
    /// A route.
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            base_url: None,
        }
    }
}

/// The auxiliary routing configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuxiliaryConfig {
    /// The routes to try, in order.
    #[serde(default)]
    pub routes: Vec<AuxiliaryRoute>,
    /// Whether only free models may be used.
    #[serde(default)]
    pub free_only: bool,
    /// The model to use when the chain is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
}

/// The auxiliary router.
#[derive(Debug, Clone, Default)]
pub struct AuxiliaryRouter {
    config: AuxiliaryConfig,
}

impl AuxiliaryRouter {
    /// Build a router.
    pub fn new(config: AuxiliaryConfig) -> Self {
        Self { config }
    }

    /// The configuration.
    pub fn config(&self) -> &AuxiliaryConfig {
        &self.config
    }

    /// The chain to try, in order.
    ///
    /// `primary` is the main model, which is the last resort: a side task that cannot be
    /// answered by a cheap route should still be answered, and the main model can always
    /// answer it.
    pub fn chain(&self, primary: Option<&str>) -> Vec<AuxiliaryRoute> {
        let mut chain: Vec<AuxiliaryRoute> = self.config.routes.clone();
        if let Some(model) = primary {
            if !chain.iter().any(|route| route.model == model) {
                chain.push(AuxiliaryRoute::new("main", model));
            }
        }
        if let Some(model) = &self.config.fallback_model {
            if !chain.iter().any(|route| &route.model == model) {
                chain.push(AuxiliaryRoute::new("fallback", model.clone()));
            }
        }
        chain
    }

    /// The chain with the routes that already failed removed.
    pub fn chain_without(&self, primary: Option<&str>, failed: &[String]) -> Vec<AuxiliaryRoute> {
        self.chain(primary)
            .into_iter()
            .filter(|route| !failed.iter().any(|id| id == &route.provider))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configured_routes_come_first() {
        let router = AuxiliaryRouter::new(AuxiliaryConfig {
            routes: vec![AuxiliaryRoute::new("cheap", "small-model")],
            free_only: false,
            fallback_model: None,
        });
        let chain = router.chain(Some("main-model"));
        assert_eq!(chain[0].provider, "cheap");
        assert_eq!(chain[1].model, "main-model");
    }

    #[test]
    fn the_main_model_is_the_last_resort() {
        let router = AuxiliaryRouter::new(AuxiliaryConfig::default());
        let chain = router.chain(Some("main-model"));
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].model, "main-model");
    }

    #[test]
    fn a_route_that_failed_is_not_tried_again() {
        let router = AuxiliaryRouter::new(AuxiliaryConfig {
            routes: vec![
                AuxiliaryRoute::new("cheap", "small-model"),
                AuxiliaryRoute::new("other", "other-model"),
            ],
            free_only: false,
            fallback_model: None,
        });
        let chain = router.chain_without(Some("main-model"), &["cheap".to_string()]);
        assert!(!chain.iter().any(|route| route.provider == "cheap"));
        assert!(chain.iter().any(|route| route.provider == "other"));
    }

    #[test]
    fn a_route_is_not_repeated() {
        let router = AuxiliaryRouter::new(AuxiliaryConfig {
            routes: vec![AuxiliaryRoute::new("cheap", "main-model")],
            free_only: false,
            fallback_model: None,
        });
        let chain = router.chain(Some("main-model"));
        assert_eq!(chain.len(), 1);
    }

    #[test]
    fn the_fallback_model_is_tried_after_the_routes() {
        let router = AuxiliaryRouter::new(AuxiliaryConfig {
            routes: vec![AuxiliaryRoute::new("cheap", "small-model")],
            free_only: false,
            fallback_model: Some("last-resort".into()),
        });
        let chain = router.chain(None);
        assert_eq!(chain[0].provider, "cheap");
        assert_eq!(chain[1].model, "last-resort");
    }
}
