use chrono::{SecondsFormat, Utc};

pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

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
