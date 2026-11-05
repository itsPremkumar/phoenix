//! Bi-temporal validity and contradiction resolution, after Graphiti.
//!
//! Every relation carries two time axes:
//!
//! * **Domain time** — `valid_at`/`invalid_at`: when the fact became, and
//!   stopped being, true in the world.
//! * **System time** — `created_at`/`expired_at`: when Phoenix learned it, and
//!   when Phoenix invalidated it.
//!
//! A new fact that contradicts a stored one (same triple, flipped polarity)
//! **expires** the stored edge instead of deleting it, so the timeline of a
//! subject stays queryable forever.

use phoenix_storage_surrealdb::GraphRelationRow;
use surrealdb::types::Datetime;

/// The first 4-digit year a text mentions, within a sane range.
pub fn year_hint(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let mut windows = bytes.windows(4).enumerate();
    while let Some((start, digits)) = windows.next() {
        if digits.iter().all(u8::is_ascii_digit)
            && (start == 0 || !bytes[start - 1].is_ascii_digit())
            && (start + 4 >= bytes.len() || !bytes[start + 4].is_ascii_digit())
        {
            let year: i64 = digits
                .iter()
                .fold(0, |acc, digit| acc * 10 + i64::from(digit - b'0'));
            if (1500..=2100).contains(&year) {
                return Some(year);
            }
        }
    }
    None
}

/// The datetime for midnight UTC on January 1st of a year, if it parses.
pub fn datetime_from_year(year: i64) -> Option<Datetime> {
    format!("{year:04}-01-01T00:00:00Z")
        .parse::<Datetime>()
        .ok()
}

/// Whether a stored relation is the same triple as an incoming one: same
/// endpoints (either direction) and the same predicate.
pub fn same_triple(stored: &GraphRelationRow, from: &str, to: &str, predicate: &str) -> bool {
    if stored.predicate != predicate {
        return false;
    }
    (stored.from_entity == from && stored.to_entity == to)
        || (stored.from_entity == to && stored.to_entity == from)
}

/// Whether an incoming fact contradicts a stored one: same triple with a
/// flipped polarity.
pub fn contradicts(stored: &GraphRelationRow, incoming_polarity: &str) -> bool {
    stored.polarity != incoming_polarity
        && stored.expired_at.is_none()
        && incoming_polarity.eq_ignore_ascii_case("negative")
            != stored.polarity.eq_ignore_ascii_case("negative")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn years_are_found_with_boundaries() {
        assert_eq!(year_hint("released in 2024 and 2025"), Some(2024));
        assert_eq!(year_hint("v15000 is not a year"), None);
        assert_eq!(year_hint("between 1999 and 2001"), Some(1999));
        assert_eq!(year_hint("no years here"), None);
    }

    #[test]
    fn year_datetimes_parse() {
        let stamp = datetime_from_year(2024).expect("parses");
        assert!(stamp.to_string().starts_with("2024-01-01"));
    }
}
