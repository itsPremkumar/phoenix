//! The clock.
//!
//! Every timestamp Phoenix writes is UTC, in RFC 3339, with a `Z` suffix. Two
//! reasons, and the second one is the important one:
//!
//! 1. A timestamp is compared to *now*, and "now" is only meaningful if every
//!    timestamp is in the same zone.
//! 2. Timestamps are stored as strings and sorted as strings. RFC 3339 in UTC sorts
//!    lexicographically in chronological order, so a string sort *is* a time sort.
//!    A local-zone timestamp does not, and an offset-bearing one only does if the
//!    offsets are all the same.
//!
//! The format is `2026-10-22T15:04:05.123Z`: year, month, day, `T`, hour, minute,
//! second, milliseconds, `Z`.

use chrono::{SecondsFormat, Utc};

/// The current time, as Phoenix writes it.
pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// The current time, truncated to whole seconds.
///
/// Some records — a commit, a run — are better compared at second resolution, so
/// two of them in the same second are not distinguishable. That is a feature: a
/// commit made twice in the same second is the same commit.
pub fn now_seconds() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_sorts_chronologically() {
        let early = "2026-01-01T00:00:00.000Z";
        let late = "2026-12-31T23:59:59.999Z";
        assert!(early < late);
    }

    #[test]
    fn the_clock_is_utc() {
        let stamp = now();
        assert!(stamp.ends_with('Z'), "{stamp}");
        assert_eq!(stamp.len(), 24, "{stamp}");
    }
}
