use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuxiliaryRoute {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

impl AuxiliaryRoute {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            base_url: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuxiliaryConfig {
    #[serde(default)]
    pub routes: Vec<AuxiliaryRoute>,
    #[serde(default)]
    pub free_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AuxiliaryRouter {
    config: AuxiliaryConfig,
}

impl AuxiliaryRouter {
    pub fn new(config: AuxiliaryConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &AuxiliaryConfig {
        &self.config
    }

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
