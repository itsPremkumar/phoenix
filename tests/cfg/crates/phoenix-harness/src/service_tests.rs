// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\service.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_settings_refuse_an_empty_mode_list() {
        let settings = HarnessRunSettings {
            modes: Vec::new(),
            ..Default::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn the_settings_refuse_an_unknown_mode() {
        let settings = HarnessRunSettings {
            modes: vec!["sideways".to_string()],
            ..Default::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn the_settings_accept_the_two_modes() {
        let settings = HarnessRunSettings {
            modes: vec!["parallel".to_string(), "sequential".to_string()],
            ..Default::default()
        };
        settings.validate().unwrap();
        assert_eq!(settings.mode_tokens().unwrap(), vec!["agg", "seq"]);
    }
