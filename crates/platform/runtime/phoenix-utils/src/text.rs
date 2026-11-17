#[must_use]
pub fn truncate_chars_plain(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    text.chars().take(max_chars).collect()
}

#[must_use]
pub fn truncate_chars_ellipsis(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let cut: String = text.chars().take(max_chars).collect();
    format!("{cut}…")
}

/// The shared slug char-walk: ASCII alphanumeric characters are lowercased and
/// kept; every other character collapses to at most one `-` between runs, with
/// no leading or trailing dash. Callers add their own fallback, length cap and
/// error semantics on top (company-workspace, office, recipes each previously
/// carried a private copy of this walk).
#[must_use]
pub fn collapse_slug(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    let mut pending_dash = false;
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.push(character.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    slug
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_passes_shorter_text_through() {
        assert_eq!(truncate_chars_plain("abc", 10), "abc");
        assert_eq!(truncate_chars_plain("", 3), "");
        assert_eq!(truncate_chars_plain("abc", 3), "abc");
    }

    #[test]
    fn plain_cuts_at_char_boundaries() {
        assert_eq!(truncate_chars_plain("abcdef", 3), "abc");
        assert_eq!(truncate_chars_plain("éééé", 2), "éé");
    }

    #[test]
    fn plain_zero_limit_is_empty() {
        assert_eq!(truncate_chars_plain("abc", 0), "");
    }

    #[test]
    fn ellipsis_passes_shorter_text_through_without_marker() {
        assert_eq!(truncate_chars_ellipsis("abc", 10), "abc");
        assert_eq!(truncate_chars_ellipsis("abc", 3), "abc");
    }

    #[test]
    fn ellipsis_appends_the_marker_when_cut() {
        assert_eq!(truncate_chars_ellipsis("abcdef", 3), "abc…");
        assert_eq!(truncate_chars_ellipsis("éééé", 2), "éé…");
    }

    #[test]
    fn ellipsis_zero_limit_is_only_the_marker() {
        assert_eq!(truncate_chars_ellipsis("abc", 0), "…");
    }

    #[test]
    fn collapse_slug_walk_is_the_shared_slugging_core() {
        assert_eq!(collapse_slug("Hello World"), "hello-world");
        assert_eq!(collapse_slug("A--B__c!"), "a-b-c");
        assert_eq!(collapse_slug("  --x--  "), "x");
        assert_eq!(collapse_slug("\u{00dc}ber Cool"), "ber-cool");
        assert_eq!(collapse_slug("!!!"), "");
        assert_eq!(collapse_slug(""), "");
        assert_eq!(collapse_slug("MiXeD123Case"), "mixed123case");
    }
}
