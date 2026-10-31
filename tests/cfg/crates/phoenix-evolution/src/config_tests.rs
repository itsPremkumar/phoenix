// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\config.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_default_configuration_is_valid() {
        assert!(EvolutionConfig::default().validate().is_ok());
    }

    #[test]
    fn zero_iterations_are_refused() {
        let config = EvolutionConfig {
            iterations: 0,
            ..Default::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn ratios_must_sum_to_one() {
        let config = EvolutionConfig {
            train_ratio: 0.5,
            val_ratio: 0.5,
            holdout_ratio: 0.5,
            ..Default::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn targets_round_trip_through_their_key() {
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        assert_eq!(target.key(), "skill:release");
        assert_eq!(EvolutionTarget::from_key("skill:release").unwrap(), target);
    }

    #[test]
    fn an_unknown_target_kind_is_refused() {
        assert!(EvolutionTarget::from_key("widget:release").is_err());
        assert!(EvolutionTarget::from_key("release").is_err());
    }

    #[test]
    fn the_optimizer_model_falls_back_to_the_evaluation_model() {
        let config = EvolutionConfig {
            eval_model: "eval".into(),
            ..Default::default()
        };
        assert_eq!(config.optimizer_model(), "eval");
        assert_eq!(config.judge_model(), "eval");
    }

    #[test]
    fn the_operators_settings_convert_into_the_engine_configuration() {
        let settings = phoenix_config::EvolutionSettings {
            iterations: 3,
            population_size: 2,
            eval_model: "eval-model".into(),
            require_approval: false,
            ..Default::default()
        };
        let config = EvolutionConfig::from(&settings);
        assert_eq!(config.iterations, 3);
        assert_eq!(config.population_size, 2);
        assert_eq!(config.eval_model, "eval-model");
        assert!(!config.require_approval);
        assert!(config.validate().is_ok());
    }
