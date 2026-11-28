// Fixture for extract_cfg_tests: braces in strings, chars, raw strings and
// comments must never terminate the inline #[cfg(test)] module early.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_inside_literals_do_not_end_the_module() {
        let json = "{\"left\": 1, \"right\": 2}";
        assert!(json.contains('{'));
        assert!(json.contains('}'));
        let raw = r#"raw } brace { and a quote ""#;
        assert!(raw.contains('}'));
        // line comment with an unmatched } brace
        /* block comment with { and } braces */
        assert_eq!(2, 2);
    }

    #[test]
    fn second_test_is_not_truncated() {
        assert_eq!(1 + 1, 2);
    }
}
