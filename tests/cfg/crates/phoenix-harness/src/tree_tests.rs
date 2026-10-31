// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\tree.rs
// original inline module name: tests

    use super::*;
    use crate::surface::phoenix_surface;

    fn tree_of(pairs: &[(&str, &str)]) -> HarnessTree {
        pairs
            .iter()
            .map(|(rel, body)| (rel.to_string(), body.to_string()))
            .collect()
    }

    #[test]
    fn normalise_rejects_escapes() {
        assert!(normalize_rel("skills/a/SKILL.md").is_ok());
        assert!(normalize_rel("../etc/passwd").is_err());
        assert!(normalize_rel("/etc/passwd").is_err());
        assert_eq!(
            normalize_rel("./skills/a/SKILL.md").unwrap(),
            "skills/a/SKILL.md"
        );
    }

    #[test]
    fn the_surface_accepts_its_own_components() {
        let surface = phoenix_surface();
        assert!(is_allowed(&surface, "systemprompt.md"));
        assert!(is_allowed(&surface, "skills/doc_review/SKILL.md"));
        assert!(is_allowed(&surface, "skills/doc_review/scripts/check.py"));
        assert!(is_allowed(&surface, "sub_agents/reviewer/AGENT.md"));
        assert!(is_allowed(&surface, "scripts/check_totals.py"));
        assert!(!is_allowed(&surface, "README.md"));
        assert!(!is_allowed(&surface, "skills/Bad Name/SKILL.md"));
    }

    #[test]
    fn an_untriggered_skill_is_rejected() {
        let surface = phoenix_surface();
        let tree = tree_of(&[
            ("systemprompt.md", "You are Phoenix."),
            (
                "skills/doc_review/SKILL.md",
                "---\nname: doc_review\ndescription: Review a doc\n---\nBody",
            ),
        ]);
        let error = validate(&surface, &tree, true, None, &[]).unwrap_err();
        assert!(error
            .to_string()
            .contains("never named in the always-on text"));
    }

    #[test]
    fn a_named_skill_validates() {
        let surface = phoenix_surface();
        let tree = tree_of(&[
            (
                "systemprompt.md",
                "You are Phoenix. When reviewing, load the `doc_review` skill.",
            ),
            (
                "skills/doc_review/SKILL.md",
                "---\nname: doc_review\ndescription: Review a document\n---\nBody",
            ),
        ]);
        let census = validate(&surface, &tree, true, None, &[]).unwrap();
        assert_eq!(census.skills, 1);
        assert_eq!(census.n_files, 2);
    }

    #[test]
    fn a_missing_script_is_rejected() {
        let surface = phoenix_surface();
        let tree = tree_of(&[("systemprompt.md", "Run `python3 scripts/check_totals.py`.")]);
        let error = validate(&surface, &tree, true, None, &[]).unwrap_err();
        assert!(error.to_string().contains("is not in the harness"));
    }

    #[test]
    fn autotrigger_adds_a_narrow_line() {
        let surface = phoenix_surface();
        let mut tree = tree_of(&[
            ("systemprompt.md", "You are Phoenix."),
            (
                "skills/doc_review/SKILL.md",
                "---\nname: doc_review\ndescription: Review a document.\n---\nBody",
            ),
        ]);
        let fixed = autotrigger(&surface, &mut tree);
        assert_eq!(fixed, vec!["doc_review".to_string()]);
        assert!(tree["guardrails.md"].contains("doc_review"));
    }

    #[test]
    fn the_diff_summarises_the_change() {
        let surface = phoenix_surface();
        let before = tree_of(&[("systemprompt.md", "a")]);
        let after = tree_of(&[("systemprompt.md", "ab"), ("skills/x/SKILL.md", "x")]);
        let diff = diff_summary(&surface, &before, &after);
        assert_eq!(diff.added, vec!["skills/x/SKILL.md".to_string()]);
        assert_eq!(diff.modified, vec!["systemprompt.md".to_string()]);
        assert_eq!(diff.always_on_char_delta, 1);
    }

    #[test]
    fn diversity_sees_a_collapse() {
        let surface = phoenix_surface();
        let one = tree_of(&[("systemprompt.md", "same")]);
        let two = tree_of(&[("systemprompt.md", "same")]);
        let three = tree_of(&[("systemprompt.md", "different")]);
        let trees = BTreeMap::from([
            ("a".to_string(), one.clone()),
            ("b".to_string(), two),
            ("c".to_string(), three),
        ]);
        let report = diversity(&trees);
        assert_eq!(report.n, 3);
        assert_eq!(report.n_distinct, 2);
        assert!(report.mean_line_jaccard < 1.0);
        let _ = surface;
    }
