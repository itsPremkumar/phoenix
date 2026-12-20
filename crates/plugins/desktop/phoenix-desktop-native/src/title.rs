//! Bounding of window titles that leave the native backend.
//!
//! Both platform backends receive titles of unbounded length from the OS: an
//! X11 property payload can be arbitrarily long, and `Win32` window text has no
//! practical limit. Titles are bounded here, in one place, so every
//! [`WindowInfo`](phoenix_desktop_types::WindowInfo) leaving the driver carries
//! at most [`MAX_TITLE_CHARS`] characters.

/// Maximum number of characters kept from a window title.
pub(crate) const MAX_TITLE_CHARS: usize = 256;

/// Keep at most [`MAX_TITLE_CHARS`] characters of `title`.
///
/// Truncation counts characters, never bytes, so a multibyte character is
/// never split.
#[must_use]
pub(crate) fn bounded_title(title: &str) -> String {
    truncate_chars(title, MAX_TITLE_CHARS)
}

/// Keep at most `max` characters of `text`.
#[must_use]
pub(crate) fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::{bounded_title, truncate_chars, MAX_TITLE_CHARS};

    #[test]
    fn an_ascii_title_over_the_limit_is_truncated() {
        let title = "a".repeat(MAX_TITLE_CHARS + 10);
        let bounded = bounded_title(&title);
        assert_eq!(bounded, "a".repeat(MAX_TITLE_CHARS));
        assert_eq!(bounded.chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn a_multibyte_title_is_cut_on_a_character_boundary() {
        // Exactly at the limit: every character is kept whole.
        let at_limit = "é".repeat(MAX_TITLE_CHARS);
        assert_eq!(bounded_title(&at_limit), at_limit);

        // Over the limit: the extra characters are dropped whole.
        let over_limit = "é".repeat(MAX_TITLE_CHARS + 1);
        let bounded = bounded_title(&over_limit);
        assert_eq!(bounded, "é".repeat(MAX_TITLE_CHARS));
        assert_eq!(bounded.chars().count(), MAX_TITLE_CHARS);

        // A four-byte character straddling the boundary is never split.
        let straddling = format!("{}🚀tail", "x".repeat(MAX_TITLE_CHARS - 1));
        let bounded = bounded_title(&straddling);
        assert!(bounded.ends_with('🚀'));
        assert_eq!(bounded.chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn a_title_under_the_limit_is_unchanged() {
        let title = "Phoenix Synthetic Fixture";
        assert_eq!(bounded_title(title), title);
    }

    #[test]
    fn an_empty_title_stays_empty() {
        assert_eq!(bounded_title(""), "");
    }

    #[test]
    fn truncation_counts_characters_not_bytes() {
        assert_eq!(truncate_chars("héllo", 2), "hé");
        assert_eq!(truncate_chars("abc", 10), "abc");
        assert_eq!(truncate_chars("a🚀b", 2), "a🚀");
    }
}
