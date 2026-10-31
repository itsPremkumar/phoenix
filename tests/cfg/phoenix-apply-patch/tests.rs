    use super::*;

    const FILE: &str = "fn main() {\n    println!(\"hello\");\n}\n";

    #[test]
    fn the_lines_are_hashed_and_numbered() {
        let lines = hash_lines(FILE);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].number, 1);
        assert_eq!(lines[0].text, "fn main() {");
        assert_eq!(lines[0].hash.len(), HASH_LENGTH);
    }

    #[test]
    fn an_edit_by_hash_lands_on_that_line() {
        let lines = hash_lines(FILE);
        let edit = LineEdit::new(
            format!("hash:{}", lines[1].hash),
            "    println!(\"goodbye\");",
        );
        let result = apply_line_edits(FILE, &[edit]).unwrap();
        assert_eq!(
            result.content,
            "fn main() {\n    println!(\"goodbye\");\n}\n"
        );
        assert_eq!(result.changes.len(), 1);
        assert_eq!(result.changes[0].number, 2);
    }

    #[test]
    fn an_edit_by_line_number_lands_on_that_line() {
        let result =
            apply_line_edits(FILE, &[LineEdit::new("line:1", "fn main() -> i32 {")]).unwrap();
        assert!(result.content.starts_with("fn main() -> i32 {"));
    }

    #[test]
    fn an_anchor_that_names_nothing_refuses_the_whole_set() {
        let lines = hash_lines(FILE);
        let edit = LineEdit::new(format!("hash:{}", lines[0].hash), "x");
        let second = LineEdit::new("line:99", "y");
        assert!(matches!(
            apply_line_edits(FILE, &[edit, second]),
            Err(HashlineError::LineNotFound { .. })
        ));
    }

    #[test]
    fn two_edits_of_the_same_line_are_refused() {
        let edit = LineEdit::new("line:1", "x");
        let second = LineEdit::new("line:1", "y");
        assert!(matches!(
            apply_line_edits(FILE, &[edit, second]),
            Err(HashlineError::DuplicateAnchor { .. })
        ));
    }

    #[test]
    fn the_trailing_newline_is_kept() {
        let result = apply_line_edits(FILE, &[LineEdit::new("line:3", "}")]).unwrap();
        assert!(result.content.ends_with("}\n"));
    }

    #[test]
    fn a_file_without_a_trailing_newline_keeps_it_that_way() {
        let result = apply_line_edits("a\nb", &[LineEdit::new("line:1", "c")]).unwrap();
        assert_eq!(result.content, "c\nb");
    }

    #[test]
    fn a_hash_that_two_lines_carry_is_ambiguous() {
        let content = "same\nsame\n";
        let hash = hash_line("same");
        assert!(matches!(
            apply_line_edits(content, &[LineEdit::new(format!("hash:{hash}"), "x")]),
            Err(HashlineError::AmbiguousAnchor { count: 2, .. })
        ));
    }

    #[test]
    fn a_malformed_anchor_is_refused() {
        assert!(matches!(
            apply_line_edits(FILE, &[LineEdit::new("line:zero", "x")]),
            Err(HashlineError::MalformedAnchor { .. })
        ));
        assert!(matches!(
            apply_line_edits(FILE, &[LineEdit::new("  ", "x")]),
            Err(HashlineError::EmptyAnchor)
        ));
    }
}

