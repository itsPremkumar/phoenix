pub mod cron_tool;

// The no-op `CronPlugin` wrapper was never constructed outside its own tests;
// scheduling is driven by `phoenix-scheduler::SchedulerPlugin` (PA-08).

use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc,
};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

pub const MAX_EXPRESSION_BYTES: usize = 512;

const MAX_LOOKAHEAD_DAYS: i64 = 366 * 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FieldSet {
    bits: u64,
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

    fn values(&self) -> impl Iterator<Item = u32> + '_ {
        (0..64).filter(move |v| self.contains(*v))
    }
}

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
    pub fn parse(expression: &str, timezone: &str) -> Result<Self, CronError> {
        let trimmed = expression.trim();
        if trimmed.is_empty() {
            return Err(CronError::Empty);
        }
        if trimmed.len() > MAX_EXPRESSION_BYTES {
            return Err(CronError::TooLong);
        }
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

    pub fn expression(&self) -> &str {
        &self.expression
    }

    pub fn timezone(&self) -> Tz {
        self.timezone
    }

    /// Sorted minute values this schedule fires on.
    pub fn minutes(&self) -> Vec<u32> {
        self.minute.values().collect()
    }

    /// Sorted hour values this schedule fires on.
    pub fn hours(&self) -> Vec<u32> {
        self.hour.values().collect()
    }

    /// Sorted day-of-month values this schedule fires on.
    pub fn days_of_month(&self) -> Vec<u32> {
        self.day_of_month.values().collect()
    }

    /// Sorted month values this schedule fires on.
    pub fn months(&self) -> Vec<u32> {
        self.month.values().collect()
    }

    /// Sorted day-of-week values in canonical numbering (1 = Sunday …
    /// 7 = Saturday), matching the parser's input numbering.
    pub fn days_of_week(&self) -> Vec<u32> {
        self.day_of_week.values().map(|value| value + 1).collect()
    }

    /// Whether the day-of-month field restricts firing (`*` is unrestricted).
    pub fn day_of_month_restricted(&self) -> bool {
        self.day_of_month.restricted
    }

    /// Whether the day-of-week field restricts firing (`*` is unrestricted).
    pub fn day_of_week_restricted(&self) -> bool {
        self.day_of_week.restricted
    }

    pub fn next_after(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let local = after.with_timezone(&self.timezone);
        let after_naive = local.naive_local();

        let mut day = local.date_naive();
        for _ in 0..MAX_LOOKAHEAD_DAYS {
            if !self.month.contains(day.month()) {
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
                    if let Some(candidate) = localize_after(naive, self.timezone, after) {
                        return Some(candidate);
                    }
                }
            }
            day += Duration::days(1);
        }
        None
    }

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

    fn day_matches(&self, day: NaiveDate) -> bool {
        let dom = self.day_of_month.contains(day.day());
        let dow = self
            .day_of_week
            .contains(day.weekday().num_days_from_sunday() as u32);
        match (self.day_of_month.restricted, self.day_of_week.restricted) {
            (false, false) => true,
            (true, false) => dom,
            (false, true) => dow,
            (true, true) => dom || dow,
        }
    }
}

pub fn parse_timezone(timezone: &str) -> Result<Tz, CronError> {
    let trimmed = timezone.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("utc") {
        return Ok(Tz::UTC);
    }
    trimmed
        .parse::<Tz>()
        .map_err(|_| CronError::UnknownTimezone(trimmed.to_string()))
}

/// Resolve a wall-clock time to the first UTC instant strictly after `after`.
/// During a DST fall-back a wall-clock time occurs twice; always taking the
/// earlier occurrence can produce an instant before `after`, which would
/// schedule a run in the past and fire it twice.
fn localize_after(
    naive: NaiveDateTime,
    timezone: Tz,
    after: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let candidate = match timezone.from_local_datetime(&naive) {
        chrono::LocalResult::Single(value) => value.with_timezone(&Utc),
        chrono::LocalResult::Ambiguous(earliest, latest) => {
            let earliest = earliest.with_timezone(&Utc);
            if earliest > after {
                earliest
            } else {
                latest.with_timezone(&Utc)
            }
        }
        chrono::LocalResult::None => return None,
    };
    (candidate > after).then_some(candidate)
}

fn first_day_of_next_month(day: NaiveDate) -> NaiveDate {
    let (year, month) = if day.month() == 12 {
        (day.year() + 1, 1)
    } else {
        (day.year(), day.month() + 1)
    };
    NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(day)
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleSummary {
    pub expression: String,
    pub timezone: String,
    pub upcoming: Vec<String>,
    pub satisfiable: bool,
}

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

pub fn now() -> DateTime<Utc> {
    Utc::now()
}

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
        let schedule = sched("0 9 * * *", "America/New_York");
        let before = at("2026-03-07T12:00:00Z");
        let after = at("2026-03-09T12:00:00Z");
        let first = schedule.next_after(before).expect("a fire time");
        let second = schedule.next_after(after).expect("a fire time");

        assert_eq!(first, at("2026-03-07T14:00:00Z"));
        assert_eq!(second, at("2026-03-09T13:00:00Z"));

        for instant in [first, second] {
            let local = instant.with_timezone(&schedule.timezone());
            assert_eq!(local.hour(), 9);
            assert_eq!(local.minute(), 0);
        }
    }

    #[test]
    fn a_schedule_fires_once_across_the_fall_back_overlap() {
        let schedule = sched("30 1 * * *", "America/New_York");
        let next = schedule
            .next_after(at("2026-11-01T00:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-11-01T05:30:00Z"));
        let following = schedule.next_after(next).expect("a later fire time");
        assert_eq!(following, at("2026-11-02T06:30:00Z"));
    }

    #[test]
    fn a_fall_back_time_already_passed_resolves_to_its_later_occurrence() {
        // 01:30 on 2026-11-01 is ambiguous in America/New_York: it happens at
        // 05:30Z (EDT) and again at 06:30Z (EST). From 06:00Z the first
        // occurrence is in the past; returning it would re-run the job.
        let schedule = sched("30 1 * * *", "America/New_York");
        let after = at("2026-11-01T06:00:00Z");
        let next = schedule.next_after(after).expect("a fire time");
        assert!(
            next > after,
            "next run must be strictly after the reference"
        );
        assert_eq!(next, at("2026-11-01T06:30:00Z"));
    }

    #[test]
    fn a_local_time_inside_the_spring_forward_gap_does_not_fire_that_day() {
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
        let schedule = sched("0 0 13 * 6", "UTC");
        let mut cursor = at("2026-10-01T00:00:00Z");
        let mut fires = Vec::new();
        for _ in 0..5 {
            let next = schedule.next_after(cursor).expect("a fire time");
            fires.push(next);
            cursor = next;
        }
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

    #[test]
    fn equiv_parser_p1_dst_spring_missing_hour() {
        // 02:30 does not exist on 2026-03-08 in America/New_York: skip the day.
        let schedule = sched("30 2 * * *", "America/New_York");
        let next = schedule
            .next_after(at("2026-03-07T12:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-03-09T06:30:00Z"));

        // The fall-back overlap still fires once, at the earliest instant.
        let overlap = sched("30 1 * * *", "America/New_York");
        assert_eq!(
            overlap.next_after(at("2026-11-01T00:00:00Z")),
            Some(at("2026-11-01T05:30:00Z"))
        );
    }

    #[test]
    fn equiv_parser_p1_leap_day() {
        let schedule = sched("0 0 29 2 *", "UTC");
        assert_eq!(
            schedule.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2028-02-29T00:00:00Z"))
        );
        assert_eq!(
            sched("0 0 30 2 *", "UTC").next_after(at("2026-01-01T00:00:00Z")),
            None
        );
    }

    #[test]
    fn equiv_parser_p1_and_union_and_sunday() {
        // Restricted day-of-month + day-of-week is a union in this grammar.
        let schedule = sched("0 0 13 * 6", "UTC");
        let mut cursor = at("2026-10-01T00:00:00Z");
        let mut fires = Vec::new();
        for _ in 0..4 {
            let next = schedule.next_after(cursor).expect("a fire time");
            fires.push(next);
            cursor = next;
        }
        assert_eq!(
            fires,
            vec![
                at("2026-10-02T00:00:00Z"),
                at("2026-10-09T00:00:00Z"),
                at("2026-10-13T00:00:00Z"),
                at("2026-10-16T00:00:00Z"),
            ]
        );

        // Canonical weekday numbering: 1 is Sunday, 7 is Saturday, 0 rejected.
        let sunday = sched("0 3 * * 1", "UTC");
        assert_eq!(
            sunday.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2026-10-04T03:00:00Z"))
        );
        let saturday = sched("0 3 * * 7", "UTC");
        assert_eq!(
            saturday.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2026-10-03T03:00:00Z"))
        );
        assert!(matches!(
            CronSchedule::parse("0 3 * * 0", "UTC"),
            Err(CronError::OutOfRange { .. })
        ));
    }

    #[test]
    fn equiv_parser_p1_seconds_and_l_are_not_in_the_five_field_grammar() {
        // Boundary pin: P1 is the five-field IANA parser. Seconds and `L`
        // belong to the automations grammar and must stay out of P1.
        assert!(matches!(
            CronSchedule::parse("30 0 0 * * *", "UTC"),
            Err(CronError::WrongFieldCount { found: 6 })
        ));
        assert!(CronSchedule::parse("0 0 L * *", "UTC").is_err());
    }

    /// R3.1 golden characterization: exact next-fire instants for the
    /// canonical engine across the time zones and calendar edges the
    /// consolidation must not change. Values are UTC instants; the local
    /// wall-clock reading is noted per case (existing targeted tests above
    /// pin the same instants for DST and leap day; this table is the single
    /// regression surface later parser delegations compare against).
    #[test]
    fn golden_next_fire_cases_across_timezones_and_calendar_edges() {
        // (expression, timezone, strictly-after anchor, expected next fire)
        let cases: &[(&str, &str, &str, Option<&str>)] = &[
            // UTC: plain daily.
            (
                "0 9 * * *",
                "UTC",
                "2026-01-01T10:00:00Z",
                Some("2026-01-02T09:00:00Z"),
            ),
            // UTC: exactly on a fire instant advances to the next day.
            (
                "0 9 * * *",
                "UTC",
                "2026-01-01T09:00:00Z",
                Some("2026-01-02T09:00:00Z"),
            ),
            // UTC: step cadence across an hour boundary.
            (
                "*/15 * * * *",
                "UTC",
                "2026-01-01T00:45:00Z",
                Some("2026-01-01T01:00:00Z"),
            ),
            // Asia/Kolkata is a fixed UTC+05:30 (no DST): 09:00 local = 03:30Z.
            (
                "0 9 * * *",
                "Asia/Kolkata",
                "2026-01-01T00:00:00Z",
                Some("2026-01-01T03:30:00Z"),
            ),
            // Asia/Kolkata: 03:30 local = 22:00Z on the previous UTC day.
            (
                "30 3 * * *",
                "Asia/Kolkata",
                "2026-01-01T00:00:00Z",
                Some("2026-01-01T22:00:00Z"),
            ),
            // Asia/Kolkata: exactly on the local fire instant advances a day.
            (
                "0 9 * * *",
                "Asia/Kolkata",
                "2026-01-01T03:30:00Z",
                Some("2026-01-02T03:30:00Z"),
            ),
            // America/New_York spring-forward: 09:00 local stays 09:00 across
            // the transition (EST 14:00Z before, EDT 13:00Z after).
            (
                "0 9 * * *",
                "America/New_York",
                "2026-03-07T12:00:00Z",
                Some("2026-03-07T14:00:00Z"),
            ),
            (
                "0 9 * * *",
                "America/New_York",
                "2026-03-09T12:00:00Z",
                Some("2026-03-09T13:00:00Z"),
            ),
            // America/New_York spring gap: 02:30 does not exist on 2026-03-08,
            // so that day is skipped entirely.
            (
                "30 2 * * *",
                "America/New_York",
                "2026-03-07T12:00:00Z",
                Some("2026-03-09T06:30:00Z"),
            ),
            // America/New_York fall-back: 01:30 occurs twice on 2026-11-01;
            // fires once at the earlier (EDT) occurrence.
            (
                "30 1 * * *",
                "America/New_York",
                "2026-11-01T00:00:00Z",
                Some("2026-11-01T05:30:00Z"),
            ),
            // Leap day: 2026/2027 have no Feb 29; next fire is 2028-02-29.
            (
                "0 0 29 2 *",
                "UTC",
                "2026-03-01T00:00:00Z",
                Some("2028-02-29T00:00:00Z"),
            ),
            // Day-of-week 7 is Saturday and 1 is Sunday (0 is rejected; see
            // day_of_week_zero_is_rejected_rather_than_aliased).
            (
                "0 3 * * 7",
                "UTC",
                "2026-10-01T00:00:00Z",
                Some("2026-10-03T03:00:00Z"),
            ),
            (
                "0 3 * * 1",
                "UTC",
                "2026-10-01T00:00:00Z",
                Some("2026-10-04T03:00:00Z"),
            ),
            // Unsatisfiable expression never fires inside the lookahead.
            ("0 0 30 2 *", "UTC", "2026-01-01T00:00:00Z", None),
        ];
        for (expression, timezone, anchor, expected) in cases {
            let schedule = sched(expression, timezone);
            let actual = schedule.next_after(at(anchor));
            let expected_instant = expected.map(at);
            assert_eq!(
                actual, expected_instant,
                "next-fire mismatch for {expression:?} in {timezone} after {anchor}"
            );
            // Every golden fire instant must also satisfy `matches`.
            if let Some(instant) = actual {
                assert!(
                    schedule.matches(instant),
                    "matches() disagrees with next_after for {expression:?} in {timezone} at {instant}"
                );
            }
        }
    }
}
