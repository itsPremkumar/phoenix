// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\skill_blocks.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn parses_block_without_user_message() {
        let text = "<skill name=\"websearch\" location=\"/skills/websearch/SKILL.md\">\nReferences are relative to /skills/websearch.\n\nRun a search.\n</skill>";
        let parsed = parse_skill_block(text).expect("parses");
        assert_eq!(
            parsed,
            ParsedSkillBlock {
                name: "websearch".to_string(),
                location: "/skills/websearch/SKILL.md".to_string(),
                content: "References are relative to /skills/websearch.\n\nRun a search."
                    .to_string(),
                user_message: None,
            }
        );
    }

    #[test]
    fn parses_block_with_user_message() {
        let text = "<skill name=\"edit\" location=\"/e/SKILL.md\">\nUse it.\n</skill>\n\nfix the bug in src/main.rs";
        let parsed = parse_skill_block(text).expect("parses");
        assert_eq!(parsed.name, "edit");
        assert_eq!(parsed.content, "Use it.");
        assert_eq!(
            parsed.user_message.as_deref(),
            Some("fix the bug in src/main.rs")
        );
    }

    #[test]
    fn a_whitespace_only_user_message_is_none() {
        // TS: `match[4]?.trim() || undefined`.
        let text = "<skill name=\"edit\" location=\"/e/SKILL.md\">\nUse it.\n</skill>\n\n   ";
        let parsed = parse_skill_block(text).expect("parses");
        assert_eq!(parsed.user_message, None);
    }

    #[test]
    fn rejects_non_block_text() {
        // The TS match is anchored to the whole text.
        for text in [
            "",
            "hello world",
            "/skill:websearch run a search",
            "<skill name=\"x\" location=\"/x\">\nbody\n",
            "prefix <skill name=\"x\" location=\"/x\">\nb\n</skill>",
            "<skill name=\"x\" location=\"/x\">\nb\n</skill> trailing",
            "<skill name=\"x\" location=\"/x\">\nb\n</skill>\nsingle-newline tail",
            // The trailing user-message group needs content: a block
            // ending with exactly the separator does not match.
            "<skill name=\"x\" location=\"/x\">\nb\n</skill>\n\n",
        ] {
            assert!(parse_skill_block(text).is_none(), "parsed {text:?}");
        }
