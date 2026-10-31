// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\goal_engine\capability.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn prompt_section_lists_capacity() {
        let manifest = CapabilityManifest {
            tools: vec!["web_search".into(), "fs_read".into()],
            toolsets: vec![],
            models: vec![ModelEntry {
                name: "test-model".into(),
                provider: "openai_compatible".into(),
                context_window: Some(128_000),
            }],
            roles: vec!["coder".into()],
            role_capacity: vec![RoleCapacity {
                role: "coder".into(),
                active_bots: 2,
            }],
            max_task_concurrency: 4,
            subagents_enabled: true,
            guardian_enabled: false,
            collaboration: "single".into(),
            delegation_depth: 2,
            deep_research_enabled: true,
            web_tools_enabled: true,
            filesystem_tools_enabled: true,
            memory_enabled: true,
            letta_enabled: false,
            storage_engine: "sqlite".into(),
            autonomy_mode: "supervised".into(),
            auto_staff: true,
            max_bots_per_goal: 8,
        };
        let text = manifest.to_prompt_section();
        assert!(text.contains("web_search"));
        assert!(text.contains("test-model (openai_compatible, ctx 128000)"));
        assert!(text.contains("4 concurrent tasks"));
        assert!(text.contains("at most 8 new bots per goal"));
        let json = manifest.to_json();
        assert_eq!(json["max_task_concurrency"], json!(4));
