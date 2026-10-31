// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\auxiliary.rs
// original inline module name: tests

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
