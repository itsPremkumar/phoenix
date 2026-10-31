// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\commands.rs
// original inline module name: autonomous_trigger_tests

    use super::{
        command_has_handler, command_is_executable, command_result_value,
        detect_lifecycle_command, rule_for_phase, LIFECYCLE_PHASES, LIFECYCLE_RULES,
    };
    use axum::http::StatusCode;
    use phoenix_brain::{Command, CommandAction};

    #[test]
    fn command_catalog_only_advertises_routes_the_api_can_execute() {
        let prompt = Command::builtin("help", "help", "show help");
        assert!(command_has_handler(&prompt));
        assert!(command_is_executable(&prompt, true));
        assert!(!command_is_executable(&prompt, false));

        let mut gated = prompt.clone();
        gated.review_gate = true;
        assert!(command_has_handler(&gated));
        assert!(!command_is_executable(&gated, true));

        let mut system = prompt;
        system.action = CommandAction::System;
        assert!(!command_has_handler(&system));
        assert!(!command_is_executable(&system, true));
    }

    #[test]
    fn review_gated_command_is_refused_with_a_machine_readable_verdict() {
        let mut command = Command::builtin("review", "review changes", "inspect changes");
        command.review_gate = true;
        let result = super::review_gate_result(&command);
        assert_eq!(result["status"], "approval_required");
        assert_eq!(result["verdict"], "blocked_needs_approval");
        assert_eq!(result["data"]["executed"], false);
        assert_eq!(result["data"]["approval_resume_available"], false);
    }

    #[test]
    fn explicit_goal_creation_phrase_selects_the_alpha_trigger() {
        let detection = detect_lifecycle_command("Create a new goal for the release", None).unwrap();
        assert_eq!(detection.1, "/goal create");
        assert_eq!(detection.2, "planning");
        assert_eq!(detection.5, "auto_goal_create");
    }

    #[test]
    fn negated_verification_request_does_not_trigger_tests() {
        assert!(detect_lifecycle_command("Do not run the tests", None).is_none());
    }

    #[test]
    fn phase_hint_biases_detection_without_fabricating_an_execution() {
        let detection = detect_lifecycle_command("Please continue", Some("research")).unwrap();
        assert_eq!(detection.1, "/research deep");
        assert_eq!(detection.2, "research");
        assert!(detection.3 > 0.0);
    }

    #[test]
    fn alpha_phase_transition_resolves_default_commands() {
        assert_eq!(rule_for_phase("planning"), Some(("auto_goal_create", "/goal create")));
        assert_eq!(rule_for_phase("verification"), Some(("auto_verify_tests", "/verify tests")));
        assert_eq!(rule_for_phase("general"), None);
    }

    #[test]
    fn every_lifecycle_rule_uses_a_public_phase_and_phase_dispatch_uses_first_rule() {
        for rule in LIFECYCLE_RULES {
            assert!(LIFECYCLE_PHASES.contains(&rule.phase));
            assert_eq!(
                rule_for_phase(rule.phase),
                LIFECYCLE_RULES
                    .iter()
                    .find(|candidate| candidate.phase == rule.phase)
                    .map(|first| (first.rule_id, first.command))
            );
        }
    }

    #[test]
    fn command_dispatch_distinguishes_missing_handler_from_other_failure() {
        let missing = command_result_value(
            StatusCode::NOT_IMPLEMENTED,
            serde_json::json!({"error":"no registered handler"}),
            "/verify tests",
        );
        assert_eq!(missing["verdict"], "not_executed_no_handler");

        let denied = command_result_value(
            StatusCode::FORBIDDEN,
            serde_json::json!({"error":"permission denied"}),
            "/verify tests",
        );
        assert_eq!(denied["verdict"], "failed");
        assert_eq!(denied["output"], "permission denied");
    }
