// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\mode.rs
// original inline module name: tests

    use super::*;

    fn ask() -> ToolDecision {
        ToolDecision::Ask {
            reason: "needs a decision".into(),
        }
    }

    fn deny() -> ToolDecision {
        ToolDecision::Deny {
            reason: "forbidden".into(),
        }
    }

    #[test]
    fn the_wire_names_are_the_ones_operators_know() {
        assert_eq!(SessionMode::AcceptEdits.as_str(), "acceptEdits");
        assert_eq!(SessionMode::BypassPermissions.as_str(), "bypassPermissions");
        assert_eq!(SessionMode::DontAsk.as_str(), "dontAsk");
        assert_eq!(
            SessionMode::parse("acceptEdits"),
            Some(SessionMode::AcceptEdits)
        );
        assert_eq!(
            SessionMode::parse("ACCEPT_EDITS"),
            Some(SessionMode::AcceptEdits)
        );
        assert_eq!(SessionMode::parse("nonsense"), None);
    }

    #[test]
    fn a_flag_beats_a_settings_file() {
        let resolution = resolve_mode(
            Some(SessionMode::Plan),
            Some(SessionMode::AcceptEdits),
            SessionMode::Default,
        );
        assert_eq!(resolution.mode, SessionMode::Plan);
        assert_eq!(resolution.source, ModeSource::Flag);
        assert!(resolution.rejected.is_none());
    }

    #[test]
    fn a_settings_file_sets_the_mode_when_no_flag_is_given() {
        let resolution = resolve_mode(None, Some(SessionMode::AcceptEdits), SessionMode::Default);
        assert_eq!(resolution.mode, SessionMode::AcceptEdits);
        assert_eq!(resolution.source, ModeSource::Settings);
    }

    #[test]
    fn a_widening_mode_is_refused_from_a_settings_file() {
        for mode in [SessionMode::Auto, SessionMode::BypassPermissions] {
            let resolution = resolve_mode(None, Some(mode), SessionMode::Default);
            assert_eq!(resolution.mode, SessionMode::Default);
            assert_eq!(resolution.source, ModeSource::Builtin);
            let rejected = resolution.rejected.expect("the refusal is reported");
            assert_eq!(rejected.mode, mode);
            assert!(rejected.reason.contains("explicit flag"));
        }
    }

    #[test]
    fn the_builtin_default_is_used_when_nothing_else_is_configured() {
        let resolution = resolve_mode(None, None, SessionMode::Default);
        assert_eq!(resolution.mode, SessionMode::Default);
        assert_eq!(resolution.source, ModeSource::Builtin);
        assert!(resolution.rejected.is_none());
    }

    #[test]
    fn a_denial_is_terminal_in_every_mode() {
        for mode in SessionMode::all() {
            let folded = fold_mode(
                *mode,
                deny(),
                CapabilityClass::Edit,
                RiskLevel::Mutating,
                Some(RiskLevel::Privileged),
            );
            assert_eq!(folded, deny(), "{mode:?} widened a denial");
        }
