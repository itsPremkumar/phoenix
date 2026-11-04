//! A self-contained cron expression parser and scheduler.
//!
//! The grammar follows the classic Vixie cron with the two extensions Phoenix needs:
//!
//! * **5 fields** — `minute hour day-of-month month day-of-week`
//! * **6 fields** — `second minute hour day-of-month month day-of-week`
//!
//! Each field accepts `*`, a literal, a `a-b` range, a `a,b,c` list, a `*/n` step, an
//! `a-b/n` step and a `a/n` step (which means "from `a` to the field maximum, every `n`").
//! Month and day names (`jan`..`dec`, `sun`..`sat`) are accepted, case-insensitively.
//!
//! Two day-matching rules are implemented, because they are the ones operators get wrong:
//!
//! * **Vixie `OR` semantics** — when *both* the day-of-month and the day-of-week fields are
//!   restricted, a day matches when *either* field matches. `0 9 15 * 1` therefore fires on
//!   the 15th *and* on every Monday, not only on Mondays that are also the 15th.
//! * **The `+` modifier** — a `+` prefix on the day-of-week field switches to `AND` semantics.
//!   `0 9 15 * +1` fires only on Mondays that are also the 15th.
//!
//! `L` is accepted in the day-of-month field and means "the last day of the month".
//!
//! Phoenix evaluates every expression in **UTC**. It ships no IANA time-zone database, so a
//! local-time schedule is the caller's job: the CLI accepts an explicit UTC offset and
//! converts it, rather than pretending to know `America/New_York`.

use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};

/// Errors raised while parsing a cron expression.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CronError {
    #[error("a cron expression needs 5 or 6 fields, found {0}")]
    FieldCount(usize),
    #[error("cron field `{field}` has an invalid value `{value}`: {reason}")]
    InvalidValue {
        field: &'static str,
        value: String,
        reason: String,
    },
    #[error("cron expression `{0}` has no reachable occurrence")]
    Unreachable(String),
}

/// The set of accepted values for one cron field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FieldSet {
    bits: u64,
}

impl FieldSet {
    fn empty() -> Self {
        Self { bits: 0 }
    }

    fn with(value: u32) -> Self {
        Self {
            bits: 1u64 << value,
        }
    }

    fn insert(&mut self, value: u32) {
        self.bits |= 1u64 << value;
    }

    fn contains(&self, value: u32) -> bool {
        self.bits & (1u64 << value) != 0
    }

    fn is_empty(&self) -> bool {
        self.bits == 0
    }

    /// The smallest value in the set, used to jump straight to the next candidate.
    #[allow(dead_code)]
    fn lowest(&self) -> Option<u32> {
        if self.bits == 0 {
            None
        } else {
            Some(self.bits.trailing_zeros())
        }
    }
}

/// A parsed cron expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    /// The original expression, kept for round-tripping and error messages.
    pub source: String,
    seconds: FieldSet,
    minutes: FieldSet,
    hours: FieldSet,
    days: FieldSet,
    months: FieldSet,
    weekdays: FieldSet,
    /// True when the day-of-month field was not `*`.
    dom_restricted: bool,
    /// True when the day-of-week field was not `*`.
    dow_restricted: bool,
    /// True when the day-of-week field carried the `+` (AND) modifier.
    dow_and: bool,
    /// True when the day-of-month field used the `L` (last day) marker.
    last_day_of_month: bool,
}

const MONTH_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// The maximum number of days the forward search will consider before giving up.
///
/// A cron expression that cannot fire within five years is treated as unreachable rather
/// than searched forever.
const SEARCH_HORIZON_DAYS: i64 = 366 * 5;

impl CronExpr {
    /// Parse a 5- or 6-field cron expression.
    pub fn parse(expression: &str) -> Result<Self, CronError> {
        let source = expression.trim();
        if source.is_empty() {
            return Err(CronError::InvalidValue {
                field: "expression",
                value: source.to_string(),
                reason: "an expression must not be empty".into(),
            });
        }
        let fields: Vec<&str> = source.split_whitespace().collect();
        if fields.len() != 5 && fields.len() != 6 {
            return Err(CronError::FieldCount(fields.len()));
        }
        let (seconds, minutes, hours, (days, last_day_of_month), months, weekdays) =
            if fields.len() == 6 {
                (
                    parse_field("second", fields[0], 0, 59, &[])?,
                    parse_field("minute", fields[1], 0, 59, &[])?,
                    parse_field("hour", fields[2], 0, 23, &[])?,
                    parse_day_of_month(fields[3])?,
                    parse_field("month", fields[4], 1, 12, &MONTH_NAMES)?,
                    parse_weekday(fields[5])?,
                )
            } else {
                (
                    FieldSet::with(0),
                    parse_field("minute", fields[0], 0, 59, &[])?,
                    parse_field("hour", fields[1], 0, 23, &[])?,
                    parse_day_of_month(fields[2])?,
                    parse_field("month", fields[3], 1, 12, &MONTH_NAMES)?,
                    parse_weekday(fields[4])?,
                )
            };

        let mut expr = Self {
            source: source.to_string(),
            seconds,
            minutes,
            hours,
            days,
            months,
            weekdays,
            dom_restricted: false,
            dow_restricted: false,
            dow_and: false,
            last_day_of_month,
        };
        expr.dom_restricted = !is_wildcard(fields[if fields.len() == 6 { 3 } else { 2 }]);
        expr.dow_restricted = !is_wildcard(fields[if fields.len() == 6 { 5 } else { 4 }]);
        expr.dow_and = fields[if fields.len() == 6 { 5 } else { 4 }].starts_with('+');
        Ok(expr)
    }

    /// The next occurrence strictly after `after`, in UTC.
    ///
    /// Returns `None` when the expression has no occurrence within the search horizon.
    pub fn next_after(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        // Start at the next whole second after `after`.
        let mut candidate = after.with_nanosecond(0)? + Duration::seconds(1);
        let limit = after + Duration::days(SEARCH_HORIZON_DAYS);

        while candidate <= limit {
            let month = candidate.month();
            if !self.months.contains(month) {
                candidate = start_of_next_month(candidate);
                continue;
            }
            if !self.day_matches(candidate) {
                candidate = start_of_next_day(candidate);
                continue;
            }
            let hour = candidate.hour();
            if !self.hours.contains(hour) {
                candidate = start_of_next_hour(candidate);
                continue;
            }
            let minute = candidate.minute();
            if !self.minutes.contains(minute) {
                candidate = start_of_next_minute(candidate);
                continue;
            }
            let second = candidate.second();
            if !self.seconds.contains(second) {
                candidate = candidate + Duration::seconds(1);
                continue;
            }
            return Some(candidate);
        }
        None
    }

    /// The most recent occurrence at or before `at`, in UTC.
    ///
    /// The search walks backwards one period at a time. Every step must land on a strictly
    /// earlier instant, or the walk would never terminate.
    pub fn previous_at_or_before(&self, at: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let mut candidate = at.with_nanosecond(0)?;
        let limit = at - Duration::days(SEARCH_HORIZON_DAYS);
        while candidate >= limit {
            let month = candidate.month();
            if !self.months.contains(month) {
                candidate = end_of_previous_month(candidate);
                continue;
            }
            if !self.day_matches(candidate) {
                candidate = end_of_previous_day(candidate);
                continue;
            }
            let hour = candidate.hour();
            if !self.hours.contains(hour) {
                candidate = end_of_previous_hour(candidate);
                continue;
            }
            let minute = candidate.minute();
            if !self.minutes.contains(minute) {
                candidate = end_of_previous_minute(candidate);
                continue;
            }
            let second = candidate.second();
            if !self.seconds.contains(second) {
                candidate = candidate - Duration::seconds(1);
                continue;
            }
            return Some(candidate);
        }
        None
    }

    /// Does this expression fire at the given instant?
    pub fn matches(&self, at: DateTime<Utc>) -> bool {
        self.months.contains(at.month())
            && self.day_matches(at)
            && self.hours.contains(at.hour())
            && self.minutes.contains(at.minute())
            && self.seconds.contains(at.second())
    }

    fn day_matches(&self, at: DateTime<Utc>) -> bool {
        let day = at.day();
        let dom_match = self.days.contains(day)
            || (self.last_day_of_month && day == days_in_month(at.year(), at.month()));
        let dow_match = self.weekdays.contains(weekday_index(at.weekday()));
        match (self.dom_restricted, self.dow_restricted) {
            (true, true) => {
                if self.dow_and {
                    dom_match && dow_match
                } else {
                    dom_match || dow_match
                }
            }
            (true, false) => dom_match,
            (false, true) => dow_match,
            (false, false) => true,
        }
    }
}

fn is_wildcard(field: &str) -> bool {
    field == "*" || field == "?" || field == "+*"
}

/// Parse one numeric field.
fn parse_field(
    name: &'static str,
    field: &str,
    min: u32,
    max: u32,
    names: &[&str],
) -> Result<FieldSet, CronError> {
    let mut set = FieldSet::empty();
    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(CronError::InvalidValue {
                field: name,
                value: field.to_string(),
                reason: "an empty list element is not allowed".into(),
            });
        }
        let (range_part, step) = match part.split_once('/') {
            Some((range, step)) => {
                let step: u32 = step.trim().parse().map_err(|_| CronError::InvalidValue {
                    field: name,
                    value: part.to_string(),
                    reason: "the step must be a positive integer".into(),
                })?;
                if step == 0 {
                    return Err(CronError::InvalidValue {
                        field: name,
                        value: part.to_string(),
                        reason: "the step must be a positive integer".into(),
                    });
                }
                (range.trim(), step)
            }
            None => (part, 1),
        };

        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((low, high)) = range_part.split_once('-') {
            (
                parse_value(name, low, min, max, names)?,
                parse_value(name, high, min, max, names)?,
            )
        } else {
            let value = parse_value(name, range_part, min, max, names)?;
            // A bare value is exactly that value. `a/n` is different: it means "from `a` to
            // the field maximum, every `n`".
            if step == 1 {
                (value, value)
            } else {
                (value, max)
            }
        };

        if start > end {
            return Err(CronError::InvalidValue {
                field: name,
                value: part.to_string(),
                reason: "the range start is after the range end".into(),
            });
        }
        let mut value = start;
        while value <= end {
            set.insert(value);
            value += step;
        }
    }
    if set.is_empty() {
        return Err(CronError::InvalidValue {
            field: name,
            value: field.to_string(),
            reason: "the field matches nothing".into(),
        });
    }
    Ok(set)
}

fn parse_value(
    field: &'static str,
    raw: &str,
    min: u32,
    max: u32,
    names: &[&str],
) -> Result<u32, CronError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CronError::InvalidValue {
            field,
            value: raw.to_string(),
            reason: "an empty value is not allowed".into(),
        });
    }
    if !names.is_empty() {
        let lowered = trimmed.to_ascii_lowercase();
        if let Some(index) = names.iter().position(|name| *name == lowered) {
            return Ok(index as u32 + min);
        }
    }
    let value: u32 = trimmed.parse().map_err(|_| CronError::InvalidValue {
        field,
        value: raw.to_string(),
        reason: format!("expected a number between {min} and {max}"),
    })?;
    if value < min || value > max {
        return Err(CronError::InvalidValue {
            field,
            value: raw.to_string(),
            reason: format!("expected a number between {min} and {max}"),
        });
    }
    Ok(value)
}

fn parse_day_of_month(field: &str) -> Result<(FieldSet, bool), CronError> {
    let trimmed = field.trim();
    if trimmed.eq_ignore_ascii_case("l") {
        // The `L` marker is tracked separately; the day-number set stays empty.
        return Ok((FieldSet::empty(), true));
    }
    if trimmed
        .split(',')
        .any(|part| part.trim().eq_ignore_ascii_case("l"))
    {
        return Err(CronError::InvalidValue {
            field: "day-of-month",
            value: field.to_string(),
            reason: "`L` cannot be combined with other day-of-month values".into(),
        });
    }
    Ok((parse_field("day-of-month", trimmed, 1, 31, &[])?, false))
}

fn parse_weekday(field: &str) -> Result<FieldSet, CronError> {
    let trimmed = field.trim();
    let body = trimmed.strip_prefix('+').unwrap_or(trimmed);
    let mut set = parse_field("day-of-week", body, 0, 7, &WEEKDAY_NAMES)?;
    // Sunday is both 0 and 7 in cron. Collapse 7 onto 0 so a single lookup answers both.
    if set.contains(7) {
        set.insert(0);
        set.bits &= !(1u64 << 7);
    }
    Ok(set)
}

fn weekday_index(weekday: chrono::Weekday) -> u32 {
    match weekday {
        chrono::Weekday::Sun => 0,
        chrono::Weekday::Mon => 1,
        chrono::Weekday::Tue => 2,
        chrono::Weekday::Wed => 3,
        chrono::Weekday::Thu => 4,
        chrono::Weekday::Fri => 5,
        chrono::Weekday::Sat => 6,
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let first_next = Utc
        .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
        .single()
        .expect("the first of a month is a valid instant");
    (first_next - Duration::days(1)).day()
}

fn start_of_next_month(at: DateTime<Utc>) -> DateTime<Utc> {
    let (year, month) = if at.month() == 12 {
        (at.year() + 1, 1)
    } else {
        (at.year(), at.month() + 1)
    };
    Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .expect("the first of a month is a valid instant")
}

fn end_of_previous_month(at: DateTime<Utc>) -> DateTime<Utc> {
    let (year, month) = if at.month() == 1 {
        (at.year() - 1, 12)
    } else {
        (at.year(), at.month() - 1)
    };
    let first = Utc
        .with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .expect("the first of a month is a valid instant");
    first - Duration::seconds(1)
}

fn start_of_next_day(at: DateTime<Utc>) -> DateTime<Utc> {
    let day = at.date_naive();
    let next = day.succ_opt().unwrap_or_else(|| {
        chrono::NaiveDate::from_ymd_opt(at.year() + 1, 1, 1).expect("a valid year")
    });
    Utc.from_utc_datetime(&next.and_hms_opt(0, 0, 0).expect("midnight is valid"))
}

fn end_of_previous_day(at: DateTime<Utc>) -> DateTime<Utc> {
    let day = at.date_naive();
    let previous = day.pred_opt().unwrap_or_else(|| {
        chrono::NaiveDate::from_ymd_opt(at.year() - 1, 12, 31).expect("a valid date")
    });
    Utc.from_utc_datetime(&previous.and_hms_opt(23, 59, 59).expect("a valid instant"))
}

fn start_of_next_hour(at: DateTime<Utc>) -> DateTime<Utc> {
    let hour = at.hour();
    if hour == 23 {
        start_of_next_day(at)
    } else {
        Utc.with_ymd_and_hms(at.year(), at.month(), at.day(), hour + 1, 0, 0)
            .single()
            .expect("a whole hour is a valid instant")
    }
}

fn end_of_previous_hour(at: DateTime<Utc>) -> DateTime<Utc> {
    let hour = at.hour();
    if hour == 0 {
        end_of_previous_day(at)
    } else {
        Utc.with_ymd_and_hms(at.year(), at.month(), at.day(), hour - 1, 59, 59)
            .single()
            .expect("a valid instant")
    }
}

fn start_of_next_minute(at: DateTime<Utc>) -> DateTime<Utc> {
    let minute = at.minute();
    if minute == 59 {
        start_of_next_hour(at)
    } else {
        Utc.with_ymd_and_hms(at.year(), at.month(), at.day(), at.hour(), minute + 1, 0)
            .single()
            .expect("a whole minute is a valid instant")
    }
}

fn end_of_previous_minute(at: DateTime<Utc>) -> DateTime<Utc> {
    let minute = at.minute();
    if minute == 0 {
        end_of_previous_hour(at)
    } else {
        Utc.with_ymd_and_hms(at.year(), at.month(), at.day(), at.hour(), minute - 1, 59)
            .single()
            .expect("a valid instant")
    }
}

/// The default stagger window applied to recurring top-of-hour cron schedules.
///
/// Many operators schedule their work for the top of the hour. Without a stagger, every
/// one of those jobs fires at the same second and the provider sees a spike.
pub const DEFAULT_TOP_OF_HOUR_STAGGER_SECONDS: u64 = 300;

/// Does the expression fire at the top of every hour?
///
/// A five-field expression is top-of-hour when the minute field is `0` and the hour field is
/// a wildcard (or a list of wildcards). A six-field expression must also pin the seconds to
/// `0`.
pub fn is_recurring_top_of_hour(expr: &str) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    let (second, minute, hour) = match fields.len() {
        5 => (None, fields[0], fields[1]),
        6 => (Some(fields[0]), fields[1], fields[2]),
        _ => return false,
    };
    if minute != "0" {
        return false;
    }
    if let Some(second) = second {
        if second != "0" {
            return false;
        }
    }
    is_wildcard_hour(hour)
}

/// Does the hour field name every hour?
///
/// `*`, `*/2` and `*, 9` all name every hour; `9` and `9-17` do not.
fn is_wildcard_hour(field: &str) -> bool {
    let mut parts = field.split(',');
    let mut any = false;
    for part in parts.by_ref() {
        let part = part.trim();
        if part.is_empty() {
            return false;
        }
        let base = part.split('/').next().unwrap_or(part);
        if base != "*" && base != "?" {
            return false;
        }
        any = true;
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("a valid timestamp")
            .with_timezone(&Utc)
    }

    #[test]
    fn every_minute_matches_each_minute() {
        let expr = CronExpr::parse("* * * * *").unwrap();
        assert!(expr.matches(at("2026-03-01T00:00:00Z")));
        assert!(expr.matches(at("2026-03-01T13:37:00Z")));
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T00:01:00Z"))
        );
    }

    #[test]
    fn daily_at_a_fixed_hour() {
        let expr = CronExpr::parse("0 7 * * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T07:00:00Z"))
        );
        assert_eq!(
            expr.next_after(at("2026-03-01T07:00:00Z")),
            Some(at("2026-03-02T07:00:00Z"))
        );
    }

    #[test]
    fn step_values_restrict_the_field() {
        let expr = CronExpr::parse("*/15 * * * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T00:15:00Z"))
        );
        assert_eq!(
            expr.next_after(at("2026-03-01T00:15:00Z")),
            Some(at("2026-03-01T00:30:00Z"))
        );
        assert!(!expr.matches(at("2026-03-01T00:07:00Z")));
    }

    #[test]
    fn ranges_and_lists_are_supported() {
        let expr = CronExpr::parse("0 9-11,14 * * *").unwrap();
        assert!(expr.matches(at("2026-03-01T09:00:00Z")));
        assert!(expr.matches(at("2026-03-01T11:00:00Z")));
        assert!(expr.matches(at("2026-03-01T14:00:00Z")));
        assert!(!expr.matches(at("2026-03-01T12:00:00Z")));
    }

    #[test]
    fn month_and_weekday_names_are_accepted() {
        let expr = CronExpr::parse("0 0 1 jan *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-06-01T00:00:00Z")),
            Some(at("2027-01-01T00:00:00Z"))
        );
        let expr = CronExpr::parse("0 0 * * mon").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-02T00:00:00Z"))
        );
    }

    #[test]
    fn day_of_month_and_day_of_week_use_or_semantics() {
        // The 15th of the month *or* any Monday.
        let expr = CronExpr::parse("0 9 15 * 1").unwrap();
        // 2026-03-02 is a Monday.
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-02T09:00:00Z"))
        );
        // The next Monday after that is 2026-03-09, and it comes before the 15th.
        assert_eq!(
            expr.next_after(at("2026-03-02T09:00:00Z")),
            Some(at("2026-03-09T09:00:00Z"))
        );
        // The 15th matches too, even though it is a Sunday.
        assert!(expr.matches(at("2026-03-15T09:00:00Z")));
        // A Tuesday that is not the 15th matches neither field.
        assert!(!expr.matches(at("2026-03-17T09:00:00Z")));
    }

    #[test]
    fn the_plus_modifier_switches_to_and_semantics() {
        // Only Mondays that are also the 15th.
        let expr = CronExpr::parse("0 9 15 * +1").unwrap();
        // 2026-06-15 is a Monday.
        assert_eq!(
            expr.next_after(at("2026-06-01T00:00:00Z")),
            Some(at("2026-06-15T09:00:00Z"))
        );
    }

    #[test]
    fn sunday_is_accepted_as_zero_and_seven() {
        let zero = CronExpr::parse("0 0 * * 0").unwrap();
        let seven = CronExpr::parse("0 0 * * 7").unwrap();
        // 2026-03-01 is a Sunday.
        assert_eq!(
            zero.next_after(at("2026-02-28T00:00:00Z")),
            Some(at("2026-03-01T00:00:00Z"))
        );
        assert_eq!(
            seven.next_after(at("2026-02-28T00:00:00Z")),
            Some(at("2026-03-01T00:00:00Z"))
        );
    }

    #[test]
    fn a_six_field_expression_carries_seconds() {
        let expr = CronExpr::parse("30 * * * * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T00:00:30Z"))
        );
        assert!(expr.matches(at("2026-03-01T05:06:30Z")));
        assert!(!expr.matches(at("2026-03-01T05:06:31Z")));
    }

    #[test]
    fn the_last_day_of_the_month_is_supported() {
        let expr = CronExpr::parse("0 0 L * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-02-01T00:00:00Z")),
            Some(at("2026-02-28T00:00:00Z"))
        );
    }

    #[test]
    fn invalid_expressions_are_refused() {
        assert!(matches!(
            CronExpr::parse("* * *").unwrap_err(),
            CronError::FieldCount(3)
        ));
        assert!(matches!(
            CronExpr::parse("60 * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
        assert!(matches!(
            CronExpr::parse("5-1 * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
        assert!(matches!(
            CronExpr::parse("*/0 * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
        assert!(matches!(
            CronExpr::parse("nonsense * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
    }

    #[test]
    fn an_unreachable_expression_returns_none() {
        // 30 February never happens.
        let expr = CronExpr::parse("0 0 30 2 *").unwrap();
        assert_eq!(expr.next_after(at("2026-01-01T00:00:00Z")), None);
    }

    #[test]
    fn previous_occurrence_is_the_mirror_of_next() {
        let expr = CronExpr::parse("0 7 * * *").unwrap();
        assert_eq!(
            expr.previous_at_or_before(at("2026-03-02T00:00:00Z")),
            Some(at("2026-03-01T07:00:00Z"))
        );
    }

    #[test]
    fn top_of_hour_expressions_are_recognized() {
        assert!(is_recurring_top_of_hour("0 * * * *"));
        assert!(is_recurring_top_of_hour("0 */2 * * *"));
        assert!(is_recurring_top_of_hour("0 0 * * * *"));
        assert!(!is_recurring_top_of_hour("30 * * * *"));
        assert!(!is_recurring_top_of_hour("0 9 * * *"));
        assert!(!is_recurring_top_of_hour("0 9-17 * * *"));
        assert!(!is_recurring_top_of_hour("0 * * *"));
        assert!(!is_recurring_top_of_hour("30 0 * * * *"));
    }
}
