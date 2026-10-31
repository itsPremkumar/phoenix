// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-apply-patch\src\seek.rs
// original inline module name: tests

    use super::seek_sequence;

    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn exact_match_finds_the_sequence() {
        let haystack = lines(&["foo", "bar", "baz"]);
        assert_eq!(
            seek_sequence(&haystack, &lines(&["bar", "baz"]), 0, false),
            Some(1)
        );
    }

    #[test]
    fn rstrip_match_ignores_trailing_whitespace() {
        let haystack = lines(&["foo   ", "bar\t\t"]);
        assert_eq!(
            seek_sequence(&haystack, &lines(&["foo", "bar"]), 0, false),
            Some(0)
        );
    }

    #[test]
    fn trim_match_ignores_leading_whitespace() {
        let haystack = lines(&["    foo   ", "   bar\t"]);
        assert_eq!(
            seek_sequence(&haystack, &lines(&["foo", "bar"]), 0, false),
            Some(0)
        );
    }

    #[test]
    fn punctuation_normalisation_matches_fancy_source() {
        let haystack = lines(&["let x = \u{201C}hello\u{201D};\u{00A0}"]);
        assert_eq!(
            seek_sequence(&haystack, &lines(&["let x = \"hello\";"]), 0, false),
            Some(0)
        );
    }

    #[test]
    fn eof_prefers_the_end_of_the_file() {
        let haystack = lines(&["dup", "middle", "dup"]);
        assert_eq!(seek_sequence(&haystack, &lines(&["dup"]), 0, true), Some(2));
        assert_eq!(
            seek_sequence(&haystack, &lines(&["dup"]), 0, false),
            Some(0)
        );
    }

    #[test]
    fn pattern_longer_than_input_returns_none() {
        let haystack = lines(&["just one line"]);
        assert_eq!(
            seek_sequence(&haystack, &lines(&["too", "many", "lines"]), 0, false),
            None
        );
    }

    #[test]
    fn empty_pattern_matches_the_start() {
        let haystack = lines(&["a"]);
        assert_eq!(seek_sequence(&haystack, &[], 1, false), Some(1));
    }
