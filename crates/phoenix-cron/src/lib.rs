//! Timezone-aware cron expression parsing and next-run computation.
//!
//! Phoenix stores scheduled work as rows; until this crate existed nothing ever evaluated
//! them, so a `kind = "cron"` row was inert. This crate gives those rows a schedule.
//!
//! # The expression format
//!
//! A schedule is a **five-field** expression:
//!
//! ```text
//! minute hour day-of-month month day-of-week
//! ```
//!
//! The field order is the familiar one, but two conventions differ from the Unix `crontab`
//! and are stated here so nobody has to guess:
//!
//! * **Day-of-week is `1-7`, where `1` is Sunday and `7` is Saturday.** `0` is rejected
//!   rather than silently aliased to Sunday, because accepting both would let two
//!   expressions mean the same thing.
//! * **The schedule is evaluated in the job's own timezone wall clock** and converted back
//!   to UTC for storage. A job that says `0 9 * * *` in `America/New_York` fires at 09:00
//!   local on every day of the year, including the days the offset changes.
//!
//! `@daily` / `@hourly` macros are **not** accepted. They are not part of the five-field
//! grammar, and accepting them would make two spellings of the same schedule.
//!
//! # What is supported in a field
//!
//! | Form | Meaning |
//! |------|---------|
//! | `*` | every value in the field's range |
//! | `a` | exactly `a` |
//! | `a-b` | the inclusive range `a..=b` |
//! | `*/n` | every `n`th value of the range |
//! | `a-b/n` | every `n`th value of the range `a..=b` |
//! | `a/n` | every `n`th value of `a..=max` |
//! | `x,y,z` | the union of the items |
//!
//! Month and day names are accepted and unambiguous: `Jan`..`Dec`, `Sun`..`Sat`, and
//! `Mon-Fri`.
//!
//! # Day-of-month and day-of-week
//!
//! When **both** the day-of-month and the day-of-week fields are restricted (neither is
//! `*`), a day matches if **either** field matches. When only one is restricted, that one
//! must match. This is the historical `crontab` rule and it is what an operator expects
//! from `0 0 13 * Fri` ("the 13th, or any Friday").

pub mod cron_tool;
pub mod plugin;

pub use plugin::CronPlugin;

use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc,
};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

/// The largest expression Phoenix accepts, in bytes.
pub const MAX_EXPRESSION_BYTES: usize = 512;

/// The largest number of days the next-run search will look ahead before giving up.
///
/// Five years covers every realistic schedule (including `0 0 29 2 *`, the leap-day
/// schedule) without allowing an unsatisfiable expression to spin forever.
const MAX_LOOKAHEAD_DAYS: i64 = 366 * 5;

/// A field of a cron expression, stored as a bitmask of the values it accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FieldSet {
    bits: u64,
    /// Whether the field was written as something other than `*`.
    ///
    /// The day-of-month / day-of-week union rule needs to know this.
    restricted: bool,
}

impl FieldSet {
    fn empty() -> Self {
        Self {
            bits: 0,
            restricted: false,
        }
    }

    fn contains(&self, value: u32) -> bool {
        value < 64 && (self.bits & (1u64 << value)) != 0
    }

    /// The accepted values, ascending.
    fn values(&self) -> impl Iterator<Item = u32> + '_ {
        (0..64).filter(move |v| self.contains(*v))
    }
}

/// The name of a cron field, used in error messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldName {
    Minute,
    Hour,
    DayOfMonth,
    Month,
    DayOfWeek,
}

impl FieldName {
    pub fn as_str(&self) -> &'static str {
        match self {
            FieldName::Minute => "minute",
            FieldName::Hour => "hour",
            FieldName::DayOfMonth => "day-of-month",
            FieldName::Month => "month",
            FieldName::DayOfWeek => "day-of-week",
        }
    }
}

impl std::fmt::Display for FieldName {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why a cron expression could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CronError {
    #[error("the cron expression is empty")]
    Empty,
    #[error("the cron expression is longer than {MAX_EXPRESSION_BYTES} bytes")]
    TooLong,
    #[error("expected 5 fields (minute hour day-of-month month day-of-week) but found {found}")]
    WrongFieldCount { found: usize },
    #[error("the {field} field is empty")]
    EmptyField { field: FieldName },
    #[error(
        "the {field} field has the value {value:?}, which is not in the allowed range {min}-{max}"
    )]
    OutOfRange {
        field: FieldName,
        value: String,
        min: u32,
        max: u32,
    },
    #[error("the {field} field has the value {value:?}, which is not a valid name")]
    UnknownName { field: FieldName, value: String },
    #[error("the {field} field has the malformed range {value:?}")]
    MalformedRange { field: FieldName, value: String },
    #[error("the {field} field has the malformed step {value:?}")]
    MalformedStep { field: FieldName, value: String },
    #[error("the {field} field has the malformed item {value:?}")]
    MalformedItem { field: FieldName, value: String },
    #[error("the timezone {0:?} is not a known IANA timezone")]
    UnknownTimezone(String),
    #[error("the {0:?} macro is not supported; write the five fields instead")]
    UnsupportedMacro(String),
}

impl CronError {
    /// A short, actionable hint for the operator, when one exists.
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            CronError::WrongFieldCount { .. } => {
                Some("a schedule is `minute hour day-of-month month day-of-week`")
            }
            CronError::UnsupportedMacro(_) => {
                Some("`0 3 * * *` is every day at 03:00; `0 0 * * 1-5` is every weekday")
            }
            CronError::UnknownTimezone(_) => {
                Some("use an IANA name such as `UTC`, `America/New_York` or `Europe/Berlin`")
            }
            _ => None,
        }
    }
}

/// A parsed, timezone-aware cron schedule.
#[derive(Debug, Clone)]
pub struct CronSchedule {
    expression: String,
    timezone: Tz,
    minute: FieldSet,
    hour: FieldSet,
    day_of_month: FieldSet,
    month: FieldSet,
    day_of_week: FieldSet,
}

impl PartialEq for CronSchedule {
    fn eq(&self, other: &Self) -> bool {
        self.expression == other.expression
            && self.timezone == other.timezone
            && self.minute == other.minute
            && self.hour == other.hour
            && self.day_of_month == other.day_of_month
            && self.month == other.month
            && self.day_of_week == other.day_of_week
    }
}

impl CronSchedule {
    /// Parse an expression in the given timezone.
    ///
    /// The timezone must be an IANA name. `UTC` is accepted as a spelling of `Etc/UTC`.
    pub fn parse(expression: &str, timezone: &str) -> Result<Self, CronError> {
        let trimmed = expression.trim();
        if trimmed.is_empty() {
            return Err(CronError::Empty);
        }
        if trimmed.len() > MAX_EXPRESSION_BYTES {
            return Err(CronError::TooLong);
        }
        // A macro is a single token starting with `@`; the five-field grammar has no such
        // token, so rejecting it explicitly is clearer than "expected 5 fields".
        if trimmed.starts_with('@') {
            return Err(CronError::UnsupportedMacro(trimmed.to_string()));
        }

        let timezone = parse_timezone(timezone)?;
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(CronError::WrongFieldCount {
                found: fields.len(),
            });
        }

        let minute = parse_field(fields[0], FieldName::Minute, 0, 59, &[])?;
        let hour = parse_field(fields[1], FieldName::Hour, 0, 23, &[])?;
        let day_of_month = parse_field(fields[2], FieldName::DayOfMonth, 1, 31, &[])?;
        let month = parse_field(
            fields[3],
            FieldName::Month,
            1,
            12,
            &[
                "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
            ],
        )?;
        // The cron day-of-week is 1-7 with 1 = Sunday. The bitmask is indexed by the offset
        // from Sunday, so the accepted value `n` lands on bit `n - 1`.
        let day_of_week_raw = parse_field(
            fields[4],
            FieldName::DayOfWeek,
            1,
            7,
            &["sun", "mon", "tue", "wed", "thu", "fri", "sat"],
        )?;
        let mut day_of_week = FieldSet::empty();
        day_of_week.restricted = day_of_week_raw.restricted;
        for value in day_of_week_raw.values() {
            day_of_week.bits |= 1u64 << (value - 1);
        }

        Ok(Self {
            expression: trimmed.to_string(),
            timezone,
            minute,
            hour,
            day_of_month,
            month,
            day_of_week,
        })
    }

    /// The expression this schedule was parsed from.
    pub fn expression(&self) -> &str {
        &self.expression
    }

    /// The timezone the schedule is evaluated in.
    pub fn timezone(&self) -> Tz {
        self.timezone
    }

    /// The next instant at or after `after` at which this schedule fires.
    ///
    /// Returns `None` when the expression cannot fire within the look-ahead window, which
    /// only happens for an expression that is unsatisfiable (for example `0 0 30 2 *`).
    pub fn next_after(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let local = after.with_timezone(&self.timezone);
        let after_naive = local.naive_local();

        let mut day = local.date_naive();
        for _ in 0..MAX_LOOKAHEAD_DAYS {
            if !self.month.contains(day.month()) {
                // Jump to the first day of the next month rather than walking the days.
                day = first_day_of_next_month(day);
                continue;
            }
            if !self.day_matches(day) {
                day += Duration::days(1);
                continue;
            }
            for hour in self.hour.values() {
                for minute in self.minute.values() {
                    let naive = match day.and_hms_opt(hour, minute, 0) {
                        Some(value) => value,
                        None => continue,
                    };
                    if naive <= after_naive {
                        continue;
                    }
                    if let Some(candidate) = localize(naive, self.timezone) {
                        return Some(candidate);
                    }
                    // A local time that does not exist (the spring-forward gap) simply does
                    // not fire; the search continues with the next candidate.
                }
            }
            day += Duration::days(1);
        }
        None
    }

    /// The next `count` fire times after `after`, in UTC and ascending.
    pub fn next_n(&self, after: DateTime<Utc>, count: usize) -> Vec<DateTime<Utc>> {
        let mut out = Vec::with_capacity(count);
        let mut cursor = after;
        for _ in 0..count {
            let Some(next) = self.next_after(cursor) else {
                break;
            };
            out.push(next);
            cursor = next;
        }
        out
    }

    /// Whether the schedule fires at the given instant.
    pub fn matches(&self, at: DateTime<Utc>) -> bool {
        let local = at.with_timezone(&self.timezone);
        if !self.minute.contains(local.minute()) {
            return false;
        }
        if !self.hour.contains(local.hour()) {
            return false;
        }
        if !self.month.contains(local.month()) {
            return false;
        }
        self.day_matches(local.date_naive())
    }

    /// The next `count` fire times rendered in the schedule's own timezone.
    ///
    /// This is what a command shows after creating a job: reading the times back is the
    /// cheapest guard against a day-of-week mix-up.
    pub fn upcoming_local(&self, after: DateTime<Utc>, count: usize) -> Vec<String> {
        self.next_n(after, count)
            .into_iter()
            .map(|at| {
                at.with_timezone(&self.timezone)
                    .format("%A %Y-%m-%d %H:%M %Z")
                    .to_string()
            })
            .collect()
    }

    /// The next fire time rendered for an operator, or a clear notice when it has none.
    pub fn describe_upcoming(&self, after: DateTime<Utc>, count: usize) -> String {
        let runs = self.upcoming_local(after, count);
        if runs.is_empty() {
            return "    (this schedule never fires — check the expression)".to_string();
        }
        runs.iter()
            .map(|line| format!("    - {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Whether a day-of-month and day-of-week pair selects the given calendar day.
    fn day_matches(&self, day: NaiveDate) -> bool {
        let dom = self.day_of_month.contains(day.day());
        // The bitmask is indexed from Sunday, matching `num_days_from_sunday`.
        let dow = self
            .day_of_week
            .contains(day.weekday().num_days_from_sunday() as u32);
        match (self.day_of_month.restricted, self.day_of_week.restricted) {
            // Neither restricted: every day matches.
            (false, false) => true,
            // Exactly one restricted: that one decides.
            (true, false) => dom,
            (false, true) => dow,
            // Both restricted: either one matching is enough.
            (true, true) => dom || dow,
        }
    }
}

/// Parse an IANA timezone name.
pub fn parse_timezone(timezone: &str) -> Result<Tz, CronError> {
    let trimmed = timezone.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("utc") {
        return Ok(Tz::UTC);
    }
    trimmed
        .parse::<Tz>()
        .map_err(|_| CronError::UnknownTimezone(trimmed.to_string()))
}

/// Turn a local wall-clock time into an instant.
///
/// A time that does not exist (the spring-forward gap) yields `None`. A time that happens
/// twice (the fall-back overlap) yields the **earlier** instant, so a job scheduled for
/// 01:30 runs once, at the first 01:30.
fn localize(naive: NaiveDateTime, timezone: Tz) -> Option<DateTime<Utc>> {
    match timezone.from_local_datetime(&naive) {
        chrono::LocalResult::Single(value) => Some(value.with_timezone(&Utc)),
        chrono::LocalResult::Ambiguous(earliest, _latest) => Some(earliest.with_timezone(&Utc)),
        chrono::LocalResult::None => None,
    }
}

/// The first day of the month after the given one.
fn first_day_of_next_month(day: NaiveDate) -> NaiveDate {
    let (year, month) = if day.month() == 12 {
        (day.year() + 1, 1)
    } else {
        (day.year(), day.month() + 1)
    };
    NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(day)
}

/// Parse one field of a cron expression into the set of values it accepts.
fn parse_field(
    spec: &str,
    field: FieldName,
    min: u32,
    max: u32,
    names: &[&str],
) -> Result<FieldSet, CronError> {
    if spec.is_empty() {
        return Err(CronError::EmptyField { field });
    }
    let restricted = spec != "*";
    let mut set = FieldSet::empty();
    set.restricted = restricted;

    for item in spec.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return Err(CronError::MalformedItem {
                field,
                value: item.to_string(),
            });
        }
        let (range_part, step) = match item.split_once('/') {
            Some((range, step)) => {
                let step = parse_step(step, field)?;
                (range, step)
            }
            None => (item, 1),
        };

        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((from, to)) = range_part.split_once('-') {
            let from = parse_value(from, field, min, max, names)?;
            let to = parse_value(to, field, min, max, names)?;
            if from > to {
                return Err(CronError::MalformedRange {
                    field,
                    value: item.to_string(),
                });
            }
            (from, to)
        } else {
            let value = parse_value(range_part, field, min, max, names)?;
            match step {
                1 => (value, value),
                // `a/n` means `a..max` every `n` steps, which is the reading an operator
                // expects from `0/15` in a minute field.
                _ => (value, max),
            }
        };

        let mut current = start;
        while current <= end {
            set.bits |= 1u64 << current;
            current += step;
        }
    }

    if set.bits == 0 {
        return Err(CronError::EmptyField { field });
    }
    Ok(set)
}

/// Parse the step of a `range/step` item.
fn parse_step(spec: &str, field: FieldName) -> Result<u32, CronError> {
    let value: u32 = spec.trim().parse().map_err(|_| CronError::MalformedStep {
        field,
        value: spec.to_string(),
    })?;
    if value == 0 {
        return Err(CronError::MalformedStep {
            field,
            value: spec.to_string(),
        });
    }
    Ok(value)
}

/// Parse one value of a field, accepting a name where the field allows one.
fn parse_value(
    spec: &str,
    field: FieldName,
    min: u32,
    max: u32,
    names: &[&str],
) -> Result<u32, CronError> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(CronError::MalformedItem {
            field,
            value: trimmed.to_string(),
        });
    }
    if let Ok(value) = trimmed.parse::<u32>() {
        if value < min || value > max {
            return Err(CronError::OutOfRange {
                field,
                value: trimmed.to_string(),
                min,
                max,
            });
        }
        return Ok(value);
    }
    let lowered = trimmed.to_ascii_lowercase();
    if let Some(index) = names.iter().position(|name| *name == lowered) {
        return Ok(index as u32 + 1);
    }
    Err(CronError::UnknownName {
        field,
        value: trimmed.to_string(),
    })
}

/// A serializable description of a schedule, used by the HTTP API and the CLI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleSummary {
    pub expression: String,
    pub timezone: String,
    /// The next fire times, rendered in the schedule's own timezone.
    pub upcoming: Vec<String>,
    /// Whether the schedule fires at all.
    pub satisfiable: bool,
}

/// Summarize a schedule for display.
pub fn summarize(
    expression: &str,
    timezone: &str,
    after: DateTime<Utc>,
    count: usize,
) -> Result<ScheduleSummary, CronError> {
    let schedule = CronSchedule::parse(expression, timezone)?;
    let upcoming = schedule.upcoming_local(after, count);
    Ok(ScheduleSummary {
        expression: schedule.expression().to_string(),
        timezone: schedule.timezone().to_string(),
        satisfiable: !upcoming.is_empty(),
        upcoming,
    })
}

/// The current instant, wrapped so callers can inject a clock in tests.
pub fn now() -> DateTime<Utc> {
    Utc::now()
}

/// A convenience for building a `NaiveTime` from an hour and a minute.
#[allow(dead_code)]
fn time_of(hour: u32, minute: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(hour, minute, 0).unwrap_or_else(|| NaiveTime::MIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("valid timestamp")
            .with_timezone(&Utc)
    }

    fn sched(expr: &str, tz: &str) -> CronSchedule {
        CronSchedule::parse(expr, tz).unwrap_or_else(|e| panic!("parse {expr:?}: {e}"))
    }

    #[test]
    fn a_daily_schedule_fires_at_the_same_local_time_across_a_dst_change() {
        // 2026-03-08 is the US spring-forward. 09:00 America/New_York is 14:00 UTC in
        // winter and 13:00 UTC in summer; the local time must not drift.
        let schedule = sched("0 9 * * *", "America/New_York");
        let before = at("2026-03-07T12:00:00Z");
        let after = at("2026-03-09T12:00:00Z");
        let first = schedule.next_after(before).expect("a fire time");
        let second = schedule.next_after(after).expect("a fire time");

        assert_eq!(first, at("2026-03-07T14:00:00Z"));
        assert_eq!(second, at("2026-03-09T13:00:00Z"));

        // Both are 09:00 in the job's own timezone.
        for instant in [first, second] {
            let local = instant.with_timezone(&schedule.timezone());
            assert_eq!(local.hour(), 9);
            assert_eq!(local.minute(), 0);
        }
    }

    #[test]
    fn a_schedule_fires_once_across_the_fall_back_overlap() {
        // 2026-11-01 is the US fall-back. 01:30 local happens twice; the schedule must
        // fire once, at the earlier instant.
        let schedule = sched("30 1 * * *", "America/New_York");
        let next = schedule
            .next_after(at("2026-11-01T00:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-11-01T05:30:00Z"));
        let following = schedule.next_after(next).expect("a later fire time");
        assert_eq!(following, at("2026-11-02T06:30:00Z"));
    }

    #[test]
    fn a_local_time_inside_the_spring_forward_gap_does_not_fire_that_day() {
        // 02:30 does not exist on 2026-03-08 in America/New_York.
        let schedule = sched("30 2 * * *", "America/New_York");
        let next = schedule
            .next_after(at("2026-03-07T12:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-03-09T06:30:00Z"));
    }

    #[test]
    fn day_of_week_one_is_sunday_and_seven_is_saturday() {
        let sunday = sched("0 3 * * 1", "UTC");
        let saturday = sched("0 3 * * 7", "UTC");
        // 2026-10-04 is a Sunday; 2026-10-03 is a Saturday.
        assert_eq!(
            sunday.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2026-10-04T03:00:00Z"))
        );
        assert_eq!(
            saturday.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2026-10-03T03:00:00Z"))
        );
    }

    #[test]
    fn day_of_week_zero_is_rejected_rather_than_aliased() {
        let error = CronSchedule::parse("0 3 * * 0", "UTC").expect_err("zero must be rejected");
        assert!(matches!(error, CronError::OutOfRange { .. }));
    }

    #[test]
    fn a_restricted_day_of_month_and_day_of_week_are_a_union() {
        // The 13th or any Friday.
        let schedule = sched("0 0 13 * 6", "UTC");
        let mut cursor = at("2026-10-01T00:00:00Z");
        let mut fires = Vec::new();
        for _ in 0..5 {
            let next = schedule.next_after(cursor).expect("a fire time");
            fires.push(next);
            cursor = next;
        }
        // October 2026: Fridays are the 2nd, 9th, 16th, 23rd, 30th; the 13th is a Tuesday.
        assert_eq!(fires[0], at("2026-10-02T00:00:00Z"));
        assert_eq!(fires[1], at("2026-10-09T00:00:00Z"));
        assert_eq!(fires[2], at("2026-10-13T00:00:00Z"));
        assert_eq!(fires[3], at("2026-10-16T00:00:00Z"));
    }

    #[test]
    fn only_a_restricted_day_of_month_decides_when_day_of_week_is_a_star() {
        let schedule = sched("0 0 13 * *", "UTC");
        let next = schedule
            .next_after(at("2026-10-01T00:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-10-13T00:00:00Z"));
    }

    #[test]
    fn a_step_produces_the_expected_cadence() {
        let schedule = sched("*/15 * * * *", "UTC");
        let fires = schedule.next_n(at("2026-10-01T00:00:00Z"), 5);
        assert_eq!(
            fires,
            vec![
                at("2026-10-01T00:15:00Z"),
                at("2026-10-01T00:30:00Z"),
                at("2026-10-01T00:45:00Z"),
                at("2026-10-01T01:00:00Z"),
                at("2026-10-01T01:15:00Z"),
            ]
        );
    }

    #[test]
    fn a_range_with_a_step_produces_the_expected_cadence() {
        let schedule = sched("0 9-17/4 * * *", "UTC");
        let fires = schedule.next_n(at("2026-10-01T00:00:00Z"), 4);
        assert_eq!(
            fires,
            vec![
                at("2026-10-01T09:00:00Z"),
                at("2026-10-01T13:00:00Z"),
                at("2026-10-01T17:00:00Z"),
                at("2026-10-02T09:00:00Z"),
            ]
        );
    }

    #[test]
    fn weekday_and_month_names_are_accepted() {
        let schedule = sched("0 3 * * mon-fri", "UTC");
        // 2026-10-03 is a Saturday, so the next fire is Monday the 5th.
        assert_eq!(
            schedule.next_after(at("2026-10-03T00:00:00Z")),
            Some(at("2026-10-05T03:00:00Z"))
        );
        let january = CronSchedule::parse("0 0 1 jan *", "UTC").unwrap();
        assert_eq!(
            january.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2027-01-01T00:00:00Z"))
        );
    }

    #[test]
    fn a_leap_day_schedule_fires_in_leap_years_only() {
        let schedule = sched("0 0 29 2 *", "UTC");
        let next = schedule
            .next_after(at("2026-03-01T00:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2028-02-29T00:00:00Z"));
    }

    #[test]
    fn an_unsatisfiable_schedule_reports_no_fire_time() {
        let schedule = sched("0 0 30 2 *", "UTC");
        assert_eq!(schedule.next_after(at("2026-01-01T00:00:00Z")), None);
        let summary = summarize("0 0 30 2 *", "UTC", at("2026-01-01T00:00:00Z"), 3).unwrap();
        assert!(!summary.satisfiable);
        assert!(summary.upcoming.is_empty());
    }

    #[test]
    fn malformed_expressions_are_rejected_with_a_typed_error() {
        assert_eq!(CronSchedule::parse("", "UTC"), Err(CronError::Empty));
        assert!(matches!(
            CronSchedule::parse("* * *", "UTC"),
            Err(CronError::WrongFieldCount { found: 3 })
        ));
        assert!(matches!(
            CronSchedule::parse("99 * * * *", "UTC"),
            Err(CronError::OutOfRange { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("@daily", "UTC"),
            Err(CronError::UnsupportedMacro(_))
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * *", "Mars/Olympus"),
            Err(CronError::UnknownTimezone(_))
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * 8", "UTC"),
            Err(CronError::OutOfRange { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * xyz", "UTC"),
            Err(CronError::UnknownName { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * 5-1", "UTC"),
            Err(CronError::MalformedRange { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("*/0 * * * *", "UTC"),
            Err(CronError::MalformedStep { .. })
        ));
    }

    #[test]
    fn a_too_long_expression_is_rejected() {
        let long = "0 ".repeat(MAX_EXPRESSION_BYTES);
        assert_eq!(CronSchedule::parse(&long, "UTC"), Err(CronError::TooLong));
    }

    #[test]
    fn matching_agrees_with_the_next_run_computation() {
        let schedule = sched("0 3 * * *", "UTC");
        let next = schedule.next_after(at("2026-10-01T00:00:00Z")).unwrap();
        assert!(schedule.matches(next));
        assert!(!schedule.matches(next + Duration::seconds(60)));
    }

    #[test]
    fn the_upcoming_rendering_names_the_local_time() {
        let schedule = sched("0 3 * * *", "America/New_York");
        let upcoming = schedule.upcoming_local(at("2026-10-01T00:00:00Z"), 2);
        assert_eq!(upcoming.len(), 2);
        assert!(upcoming[0].contains("03:00"));
        assert!(upcoming[0].contains("EDT"));
    }

    #[test]
    fn utc_is_accepted_as_a_timezone_spelling() {
        assert_eq!(parse_timezone("UTC").unwrap(), Tz::UTC);
        assert_eq!(parse_timezone("utc").unwrap(), Tz::UTC);
        assert_eq!(parse_timezone("").unwrap(), Tz::UTC);
    }

    #[test]
    fn the_next_run_is_strictly_after_the_reference_instant() {
        let schedule = sched("0 3 * * *", "UTC");
        let exact = at("2026-10-01T03:00:00Z");
        // Firing at the exact instant already consumed, so the next one is the following day.
        assert_eq!(schedule.next_after(exact), Some(at("2026-10-02T03:00:00Z")));
    }

    #[test]
    fn a_schedule_with_a_list_of_values_fires_on_each_of_them() {
        let schedule = sched("0 3,15 * * *", "UTC");
        let fires = schedule.next_n(at("2026-10-01T00:00:00Z"), 4);
        assert_eq!(
            fires,
            vec![
                at("2026-10-01T03:00:00Z"),
                at("2026-10-01T15:00:00Z"),
                at("2026-10-02T03:00:00Z"),
                at("2026-10-02T15:00:00Z"),
            ]
        );
    }
}
