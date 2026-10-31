// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-apply-patch\src\text.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn crlf_terminators_are_preserved() {
        let mut file = SourceFile::parse("a\r\nb\r\nc");
        let lines = file.line_texts();
        assert_eq!(lines, vec!["a", "b", "c"]);
        file.apply_replacements(&[(1, 1, vec!["B".to_string()])]);
        assert_eq!(file.into_contents(), "a\r\nB\r\nc\r\n");
    }

    #[test]
    fn inserted_lines_use_the_first_seen_ending() {
        let file = SourceFile::parse("a\r\nb\r\n");
        let mut file = file;
        file.apply_replacements(&[(0, 0, vec!["new".to_string()])]);
        assert_eq!(file.into_contents(), "new\r\na\r\nb\r\n");
    }

    #[test]
    fn lf_is_the_fallback_ending() {
        let mut file = SourceFile::parse("");
        file.apply_replacements(&[(0, 0, vec!["new".to_string()])]);
        assert_eq!(file.into_contents(), "new\n");
    }

    #[test]
    fn bare_cr_is_recognized_as_an_ending() {
        let file = SourceFile::parse("a\rb\r");
        assert_eq!(file.line_texts(), vec!["a", "b"]);
        assert_eq!(file.into_contents(), "a\rb\r");
    }

    #[test]
    fn mixed_endings_survive_a_replacement() {
        let mut file = SourceFile::parse("keep\r\nold\nend");
        file.apply_replacements(&[(1, 1, vec!["new".to_string()])]);
        assert_eq!(file.into_contents(), "keep\r\nnew\r\nend\r\n");
    }
