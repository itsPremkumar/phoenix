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
}
