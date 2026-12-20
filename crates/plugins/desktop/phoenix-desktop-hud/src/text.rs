//! Deterministic placeholder text measurement.
//!
//! Until a real font backend is linked, every character occupies one fixed
//! advance. The model is deliberately simple and deterministic: one cell per
//! Unicode scalar value, no kerning and no shaping. It is accurate enough to
//! size chips and to truncate text; [`fit`] only ever drops whole characters,
//! never bytes, so multibyte text stays valid UTF-8.

/// Width of one character cell in pixels under the placeholder model.
pub const CHAR_ADVANCE_PX: u32 = 8;

/// The character appended to text that [`fit`] shortens.
pub const ELLIPSIS: char = '…';

/// Width of `text` in pixels under the placeholder model.
///
/// Every character counts as one [`CHAR_ADVANCE_PX`] cell, whatever its
/// script or byte length.
#[must_use]
pub fn width_px(text: &str) -> u32 {
    let count = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    count.saturating_mul(CHAR_ADVANCE_PX)
}

/// Shorten `text` until it fits `max_width_px`.
///
/// Text that already fits is returned unchanged. Otherwise the result keeps
/// whole characters only and ends with [`ELLIPSIS`]; when there is not even
/// room for one character plus the ellipsis, the result is empty.
#[must_use]
pub fn fit(text: &str, max_width_px: u32) -> String {
    if width_px(text) <= max_width_px {
        return text.to_string();
    }
    if max_width_px < CHAR_ADVANCE_PX {
        return String::new();
    }
    // One cell is reserved for the ellipsis.
    let budget = max_width_px.saturating_sub(CHAR_ADVANCE_PX);
    let mut fitted = String::new();
    let mut width: u32 = 0;
    for character in text.chars() {
        if width.saturating_add(CHAR_ADVANCE_PX) > budget {
            break;
        }
        fitted.push(character);
        width = width.saturating_add(CHAR_ADVANCE_PX);
    }
    fitted.push(ELLIPSIS);
    fitted
}

#[cfg(test)]
mod tests {
    use super::{fit, width_px, CHAR_ADVANCE_PX, ELLIPSIS};

    #[test]
    fn width_counts_one_cell_per_character() {
        assert_eq!(width_px(""), 0);
        assert_eq!(width_px("abc"), 3 * CHAR_ADVANCE_PX);
        // Multibyte characters are still one cell each.
        assert_eq!(width_px("日本語"), 3 * CHAR_ADVANCE_PX);
    }

    #[test]
    fn text_that_fits_is_unchanged() {
        assert_eq!(fit("abc", 3 * CHAR_ADVANCE_PX), "abc");
        assert_eq!(fit("abc", u32::MAX), "abc");
    }

    #[test]
    fn truncation_reserves_a_cell_for_the_ellipsis() {
        assert_eq!(fit("abcdef", 4 * CHAR_ADVANCE_PX), "abc…");
    }

    #[test]
    fn multibyte_characters_are_never_split() {
        let fitted = fit("日本語", 2 * CHAR_ADVANCE_PX);
        assert_eq!(fitted, "日…");
        assert!(fitted.ends_with(ELLIPSIS));
    }

    #[test]
    fn no_room_yields_empty() {
        assert_eq!(fit("abc", 0), "");
        assert_eq!(fit("abc", CHAR_ADVANCE_PX - 1), "");
    }

    #[test]
    fn empty_text_stays_empty() {
        assert_eq!(fit("", 10), "");
    }
}
