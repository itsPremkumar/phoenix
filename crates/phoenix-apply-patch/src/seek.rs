//! Fuzzy line-sequence matching for patch context.
//!
//! Matches are attempted with decreasing strictness: exact, ignoring trailing whitespace,
//! ignoring leading and trailing whitespace, then comparing after normalising common
//! typographic punctuation to ASCII (mirrors `git apply`'s tolerance for fancy quotes and
//! dashes in source files).

/// Find `pattern` within `lines` at or after `start`, returning its starting index.
///
/// When `eof` is true the search begins at the end of the file first (so patterns intended
/// to match file endings win), falling back to the normal search. An empty pattern matches
/// `start`; a pattern longer than the haystack can never match.
pub(crate) fn seek_sequence(
    lines: &[String],
    pattern: &[String],
    start: usize,
    eof: bool,
) -> Option<usize> {
    if pattern.is_empty() {
        return Some(start);
    }
    if pattern.len() > lines.len() {
        return None;
    }
    let search_start = if eof && lines.len() >= pattern.len() {
        (lines.len() - pattern.len()).max(start)
    } else {
        start
    };
    let last_start = lines.len().saturating_sub(pattern.len());

    for index in search_start..=last_start {
        if lines[index..index + pattern.len()] == *pattern {
            return Some(index);
        }
    }
    for index in search_start..=last_start {
        if lines[index..index + pattern.len()]
            .iter()
            .zip(pattern)
            .all(|(line, pat)| line.trim_end() == pat.trim_end())
        {
            return Some(index);
        }
    }
    for index in search_start..=last_start {
        if lines[index..index + pattern.len()]
            .iter()
            .zip(pattern)
            .all(|(line, pat)| line.trim() == pat.trim())
        {
            return Some(index);
        }
    }
    for index in search_start..=last_start {
        if lines[index..index + pattern.len()]
            .iter()
            .zip(pattern)
            .all(|(line, pat)| normalise(line) == normalise(pat))
        {
            return Some(index);
        }
    }
    None
}

/// Lower-common-denominator form of a line: trimmed with typographic punctuation folded
/// to ASCII equivalents.
fn normalise(line: &str) -> String {
    line.trim()
        .chars()
        .map(|character| match character {
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
            | '\u{2212}' => '-',
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            '\u{00A0}' | '\u{2002}' | '\u{2003}' | '\u{2004}' | '\u{2005}' | '\u{2006}'
            | '\u{2007}' | '\u{2008}' | '\u{2009}' | '\u{200A}' | '\u{202F}' | '\u{205F}'
            | '\u{3000}' => ' ',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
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
}
