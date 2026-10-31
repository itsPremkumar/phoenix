// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\glob.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn literal_matches_only_itself() {
        let glob = Glob::new("persona.md").expect("compiles");
        assert!(glob.matches("persona.md"));
        assert!(!glob.matches("other.md"));
        assert!(!glob.matches("sub/persona.md"));
    }

    #[test]
    fn star_stays_inside_one_segment() {
        let glob = Glob::new("*.md").expect("compiles");
        assert!(glob.matches("persona.md"));
        assert!(!glob.matches("sub/persona.md"));
    }

    #[test]
    fn double_star_crosses_segments() {
        let glob = Glob::new("**/notes.md").expect("compiles");
        assert!(glob.matches("notes.md"));
        assert!(glob.matches("a/notes.md"));
        assert!(glob.matches("a/b/notes.md"));
        assert!(!glob.matches("a/other.md"));
    }

    #[test]
    fn double_star_segment_matches_zero_or_more_segments() {
        let glob = Glob::new("reference/**").expect("compiles");
        assert!(glob.matches("reference/notes.md"));
        assert!(glob.matches("reference/deep/notes.md"));
        assert!(!glob.matches("reference"));
    }

    #[test]
    fn question_mark_matches_exactly_one_character() {
        let glob = Glob::new("a?c.md").expect("compiles");
        assert!(glob.matches("abc.md"));
        assert!(!glob.matches("ac.md"));
        assert!(!glob.matches("a/c.md"));
    }

    #[test]
    fn partial_double_star_is_refused() {
        assert!(Glob::new("a**b").is_err());
    }

    #[test]
    fn parent_segments_are_refused() {
        assert!(Glob::new("../secrets").is_err());
        assert!(Glob::new("a/../b").is_err());
    }

    #[test]
    fn leading_separator_is_refused() {
        assert!(Glob::new("/etc/passwd").is_err());
    }
