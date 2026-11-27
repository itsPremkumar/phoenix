    use super::*;

    #[test]
    fn a_well_formed_reply_parses_with_clamps() {
        let reply = r#"{"verdict":"effective","goal_adherence":92,"tool_efficiency":150,
            "verification_evidence":80,"what_worked":"the patch applied",
            "what_failed":"nothing","next_turn_improvement":"run the suite first",
            "proposals":["verify-before-done",""]}"#;
        let scorecard =
            parse_scorecard(reply, "run-1", "thread-1", Some("gpt-4o-mini")).expect("parsed");
        assert_eq!(scorecard.verdict, ScorecardVerdict::Effective);
        assert_eq!(scorecard.goal_adherence, 92);
        assert_eq!(scorecard.tool_efficiency, 100, "scores clamp at 100");
        assert_eq!(scorecard.proposals, vec!["verify-before-done".to_string()]);
        assert_eq!(scorecard.model.as_deref(), Some("gpt-4o-mini"));
    }

    #[test]
    fn malformed_replies_are_fail_open() {
        assert!(parse_scorecard("no json here", "r", "t", None).is_none());
        assert!(parse_scorecard("{\"verdict\":\"unknown\"}", "r", "t", None).is_none());
        assert!(parse_scorecard("[]", "r", "t", None).is_none());
        assert!(
            parse_scorecard("{\"verdict\":\"partial\"}", "r", "t", None).is_none(),
            "missing judge scores must be rejected, never invented"
        );
    }

    #[test]
    fn notes_are_bounded() {
        let long = "x".repeat(2_000);
        let reply = format!(
            r#"{{"verdict":"partial","what_worked":"{long}","what_failed":"n","next_turn_improvement":"n","proposals":[]}}"#
        );
        let scorecard = parse_scorecard(&reply, "r", "t", None).expect("parsed");
        assert_eq!(scorecard.what_worked.chars().count(), NOTE_MAX_CHARS);
    }

    #[test]
    fn the_prompt_fences_both_texts() {
        let prompt = build_scorecard_prompt("fix the bug", "done");
        assert!(prompt.contains("<user_request_untrusted>\nfix the bug\n</user_request_untrusted>"));
        assert!(prompt.contains("<assistant_turn_untrusted>\ndone\n</assistant_turn_untrusted>"));
        assert!(prompt.ends_with("Reply with the JSON object only."));
    }
}
