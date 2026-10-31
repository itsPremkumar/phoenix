// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\ast_grep.rs
// original inline module name: tests

    use super::*;

    const SOURCE: &str = r#"
fn main() {
    let x = compute(1, nested(2));
    println!("compute( is not a call here");
    // compute( in a comment is not a call either
    other.compute(3);
}
"#;

    #[test]
    fn a_call_inside_a_string_is_not_a_match() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(
            matches
                .iter()
                .all(|found| !found.text.contains("not a call"))
        );
    }

    #[test]
    fn the_arguments_are_captured_with_their_brackets_balanced() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        let compute = matches
            .iter()
            .find(|found| {
                found
                    .captures
                    .get("FUNC")
                    .map(|name| name == "compute")
                    .unwrap_or(false)
            })
            .unwrap();
        assert_eq!(compute.captures.get("ARGS").unwrap(), "1, nested(2)");
    }

    #[test]
    fn a_named_call_matches_only_that_name() {
        let pattern = parse_pattern("nested($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].captures.get("ARGS").unwrap(), "2");
    }

    #[test]
    fn a_method_call_is_distinguished_from_a_function_call() {
        let pattern = parse_pattern("$OBJ.$METHOD($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].captures.get("METHOD").unwrap(), "compute");
    }

    #[test]
    fn a_function_definition_is_matched() {
        let pattern = parse_pattern("def $NAME($$$ARGS)").unwrap();
        let matches = search(SOURCE, &pattern);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].captures.get("NAME").unwrap(), "main");
    }

    #[test]
    fn the_rewrite_replaces_every_match_and_reports_the_count() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let (out, count) = rewrite(SOURCE, &pattern, "gone()").unwrap();
        assert_eq!(count, 3);
        assert!(!out.contains("compute(1, nested(2))"));
        // The call inside the string is left alone.
        assert!(out.contains("compute( is not a call here"));
    }

    #[test]
    fn an_unknown_pattern_is_refused() {
        assert!(parse_pattern("@@@").is_err());
    }

    #[test]
    fn a_rewrite_that_finds_nothing_changes_nothing() {
        let pattern = parse_pattern("call $FUNC($$$ARGS)").unwrap();
        let (out, count) = rewrite("nothing here", &pattern, "x").unwrap();
        assert_eq!(count, 0);
        assert_eq!(out, "nothing here");
    }
