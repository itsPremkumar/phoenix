// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\substrate\codex.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_argv_carries_the_contract() {
        let substrate = CodexSubstrate::new("/bin/codex", "/home/codex", "/tmp");
        let argv = substrate.exec_argv("do the thing", Path::new("/work"), "gpt-5");
        assert!(argv.contains(&"exec".to_string()));
        assert!(argv.contains(&"--ephemeral".to_string()));
        assert!(argv.contains(&"--json".to_string()));
        assert!(argv.contains(&"--dangerously-bypass-hook-trust".to_string()));
        assert!(argv.contains(&"/work".to_string()));
        assert!(argv.contains(&"model_reasoning_effort=\"high\"".to_string()));
    }

    #[test]
    fn the_environment_comes_from_the_codex_home() {
        let substrate = CodexSubstrate::new("/bin/codex", "/home/codex", "/tmp");
        let mut base = BTreeMap::new();
        base.insert(
            "OPENAI_BASE_URL".to_string(),
            "http://elsewhere".to_string(),
        );
        base.insert("PATH".to_string(), "/usr/bin".to_string());
        let env = substrate.exec_env(&base);
        assert!(!env.contains_key("OPENAI_BASE_URL"));
        assert_eq!(env.get("CODEX_HOME").unwrap(), "/home/codex");
        assert!(env.get("PATH").unwrap().starts_with("/home/codex"));
    }

    #[test]
    fn the_renderer_reads_the_shared_grammar() {
        let dir = tempfile::tempdir().unwrap();
        let stream = dir.path().join("stream.jsonl");
        std::fs::write(
            &stream,
            concat!(
                r#"{"type":"item","item":{"id":"i1","type":"command_execution","command":"ls -la","aggregated_output":"total 0","exit_code":0}}"#,
                "\n",
                r#"{"type":"item","item":{"id":"i2","type":"agent_message","text":"all done"}}"#,
                "\n",
                r##"{"type":"item","item":{"id":"i3","type":"user_message","text":"# AGENTS.md instructions\nbe careful"}}"##,
                "\n",
            ),
        )
        .unwrap();
        let rendered = render_events(&stream, 50_000, 200_000, 2000);
        assert!(rendered.contains("[ACTION] shell: ls -la"));
        assert!(rendered.contains("[OBSERVATION] total 0"));
        assert!(rendered.contains("[ASSISTANT] all done"));
        assert!(rendered.contains("[HARNESS AGENTS.md]"));
