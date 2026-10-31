// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\spawn.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_blank_goal_is_refused_and_a_real_one_passes() {
        let error = SpawnRequest::new("   ")
            .validate()
            .expect_err("a blank goal is refused");
        assert!(error.to_string().contains("required"), "{error}");
        assert!(SpawnRequest::new("summarise the diff").validate().is_ok());
    }

    #[test]
    fn reserved_and_malformed_parameters_are_refused() {
        let error = SpawnRequest::new("x")
            .parameters_push("preset", serde_json::json!(1))
            .validate()
            .expect_err("core fields are reserved");
        assert!(error.to_string().contains("reserved"), "{error}");

        let error = SpawnRequest::new("x")
            .parameters_push("BadName", serde_json::json!(1))
            .validate()
            .expect_err("names must match the vocabulary");
        assert!(error.to_string().contains("^[a-z]"), "{error}");
    }

    #[test]
    fn the_output_schema_must_be_an_object() {
        let error = SpawnRequest::new("x")
            .with_output_schema(serde_json::json!("nope"))
            .validate()
            .expect_err("a schema is an object");
        assert!(error.to_string().contains("JSON schema object"), "{error}");
        assert!(
            SpawnRequest::new("x")
                .with_output_schema(serde_json::json!({"type": "object"}))
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn the_effective_prompt_folds_soul_guidelines_goal_and_context() {
        let mut request = SpawnRequest::new("Find the memory leak").with_context("The diff is in /tmp");
        request.parameters.insert("depth".into(), serde_json::json!("deep"));
        let context = ChildContext {
            run_id: RunId::new(),
            request: request.clone(),
            spec: ResolvedSpec {
                preset_id: Some("deep-research".into()),
                role_id: Some("researcher".into()),
                soul: "You are a research specialist.".into(),
                guidelines: vec!["Cite every source.".into()],
                toolsets: vec![],
                output_schema: None,
            },
            budget: Budget::default(),
            lineage: Lineage::root(&RunId::new()),
            cancel: CancelFlag::new(),
            progress: ProgressReporter::new("x".into(), Arc::new(crate::events::NullEventSink)),
        };
        let prompt = context.effective_prompt();
        assert!(prompt.starts_with("You are a research specialist."), "{prompt}");
        assert!(prompt.contains("- Cite every source."));
        assert!(prompt.contains("Goal: Find the memory leak"));
        assert!(prompt.contains("Context:\nThe diff is in /tmp"));
