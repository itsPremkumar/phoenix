// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\features.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_report_reflects_the_configuration() {
        let mut config = Config::default();
        assert!(report(&config).iter().any(
            |feature| feature.name == "web_search" && feature.state == FeatureState::Available
        ));
        config.tools.web_search = true;
        assert!(report(&config)
            .iter()
            .any(|feature| feature.name == "web_search" && feature.state == FeatureState::Enabled));
        config.tools.image_generation = true;
        assert!(
            report(&config)
                .iter()
                .any(|feature| feature.name == "image_generation"
                    && feature.state == FeatureState::Unavailable),
            "image generation without a model is unavailable"
        );
    }
