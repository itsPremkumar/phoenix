// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-automations\src\spec.rs
// original inline module name: tests

    use super::*;

    fn spec() -> ExecutionSpec {
        let mut spec = ExecutionSpec::new("Report the open commitments");
        spec.success_criteria = vec!["Every open commitment is listed".to_string()];
        spec.output_instructions = "A short table.".to_string();
        spec.no_result_text = Some("No open commitments.".to_string());
        spec
    }

    #[test]
    fn a_well_formed_contract_passes_the_preflight() {
        assert!(spec().preflight(&[], &[]).is_ok());
    }

    #[test]
    fn an_empty_goal_is_refused() {
        let spec = ExecutionSpec::new("   ");
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::Empty { field: "goal" })
        ));
    }

    #[test]
    fn an_unknown_contract_version_is_refused() {
        let mut spec = spec();
        spec.version = 99;
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::UnsupportedVersion { found: 99, .. })
        ));
    }

    #[test]
    fn an_oversized_goal_is_refused() {
        let mut spec = spec();
        spec.goal = "x".repeat(MAX_GOAL_BYTES + 1);
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::TooLarge { field: "goal", .. })
        ));
    }

    #[test]
    fn too_many_success_criteria_are_refused() {
        let mut spec = spec();
        spec.success_criteria = (0..MAX_SUCCESS_CRITERIA + 1)
            .map(|index| format!("criterion {index}"))
            .collect();
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::TooMany {
                field: "success_criteria",
                ..
            })
        ));
    }

    #[test]
    fn a_contract_may_not_widen_the_jobs_capabilities() {
        let mut spec = spec();
        spec.allowed_capabilities = vec!["shell_exec".to_string()];
        // The job does not allow it, so the contract is refused rather than honoured.
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::CapabilityNotAllowed { .. })
        ));
        // The job does allow it, so the contract is accepted.
        assert!(spec.preflight(&["shell_exec".to_string()], &[]).is_ok());
    }

    #[test]
    fn a_contract_may_not_require_a_skill_the_job_does_not_declare() {
        let mut spec = spec();
        spec.required_skills = vec!["commitment-digest".to_string()];
        assert!(matches!(
            spec.preflight(&[], &[]),
            Err(SpecError::SkillNotRequired { .. })
        ));
        assert!(spec
            .preflight(&[], &["commitment-digest".to_string()])
            .is_ok());
    }

    #[test]
    fn the_prompt_is_assembled_from_the_contract() {
        let prompt = spec().render_prompt();
        assert!(prompt.contains("Report the open commitments"));
        assert!(prompt.contains("Every open commitment is listed"));
        assert!(prompt.contains("A short table."));
        assert!(prompt.contains("No open commitments."));
    }

    #[test]
    fn a_contract_without_a_nothing_to_report_text_does_not_ask_for_one() {
        let mut spec = spec();
        spec.no_result_text = None;
        let prompt = spec.render_prompt();
        assert!(!prompt.contains("nothing to report"));
    }
