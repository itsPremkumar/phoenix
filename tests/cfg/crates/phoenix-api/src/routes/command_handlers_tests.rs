// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\command_handlers.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn two_token_command_spellings_resolve_to_the_catalog_form() {
        assert_eq!(canonical_name("skill", "create pdf stuff"), "skill:create");
        assert_eq!(remapped_arguments("skill", "create pdf stuff"), "pdf stuff");
        assert_eq!(canonical_name("security", "review"), "security-review");
        assert_eq!(remapped_arguments("security", "review"), "");
        assert_eq!(canonical_name("doctor", ""), "doctor");
        assert_eq!(remapped_arguments("doctor", "extra"), "extra");
        assert_eq!(canonical_name("custom", "words"), "custom");
    }

    #[test]
    fn a_skill_create_grammar_is_exactly_name_and_description() {
        let (name, description, error) = parse_skill_create_args("pdf-parser");
        assert_eq!(name, "pdf-parser");
        assert_eq!(description, "Autonomous skill for pdf parser");
        assert!(error.is_none());

        let (name, description, error) =
            parse_skill_create_args("pdf-parser description: Extract tables");
        assert_eq!(name, "pdf-parser");
        assert_eq!(description, "Extract tables");
        assert!(error.is_none());

        let (_, _, error) = parse_skill_create_args("my new skill quietly");
        assert!(error.is_some(), "stray trailing text must be refused");

        let (_, _, error) = parse_skill_create_args("x description: a b other: c");
        assert!(error.is_some(), "a second option must be refused");
    }

    #[test]
    fn a_skill_name_is_a_hyphen_case_path_segment() {
        assert!(validate_skill_name("pdf-parser").is_none());
        assert!(validate_skill_name("../evil").is_some());
        assert!(validate_skill_name("Has Dots.name").is_some());
        assert!(validate_skill_name(&"a".repeat(65)).is_some());
    }

    #[test]
    fn a_skill_description_is_one_frontmatter_safe_line() {
        assert!(validate_skill_description("Extract tables from PDFs").is_none());
        assert!(validate_skill_description("two\nlines").is_some());
        assert!(validate_skill_description("separator --- inside").is_some());
        assert!(validate_skill_description(&"x".repeat(501)).is_some());
    }

    #[test]
    fn a_cron_expression_rejects_out_of_range_fields() {
        assert!(validate_cron_expression("*/15 * * * *").is_some());
        assert!(validate_cron_expression("0 0 */2 * *").is_some());
        assert!(validate_cron_expression("0 0 1 JAN *").is_some());
        assert!(validate_cron_expression("*/15 * * *").is_none(), "4 fields");
        assert!(validate_cron_expression("*/15 * * * * *").is_none(), "6 fields");
        assert!(validate_cron_expression("0 25 * * *").is_none(), "hour 25");
        assert!(validate_cron_expression("*/15 * * FOO *").is_none(), "bad name");
        assert!(validate_cron_expression("*/0 * * * *").is_none(), "zero step");
    }

    #[test]
    fn an_interval_becomes_a_cron_only_when_exact() {
        assert_eq!(
            interval_to_cron("every 30m").as_deref(),
            Some("*/30 * * * *")
        );
        assert_eq!(interval_to_cron("every 6h").as_deref(), Some("0 */6 * * *"));
        assert_eq!(interval_to_cron("every 1d").as_deref(), Some("0 0 */1 * *"));
        assert!(interval_to_cron("every 7h").is_none(), "7 does not divide 24");
        assert!(interval_to_cron("every 90m").is_none(), "over the field");
        assert!(interval_to_cron("weekly").is_none());
    }

    #[test]
    fn derived_status_is_fail_closed() {
        assert_eq!(derive_overall(&[]), "not_ready");
        let pass = probe_check("a", true, "ok".into(), None);
        assert_eq!(derive_overall(&[pass.clone()]), "ready");
        let unknown = probe_check("b", false, "not run".into(), Some("unknown"));
        assert_eq!(derive_overall(&[pass.clone(), unknown.clone()]), "degraded");
        let failed = probe_check("c", false, "no".into(), None);
        assert_eq!(derive_overall(&[pass, unknown, failed]), "not_ready");
    }
