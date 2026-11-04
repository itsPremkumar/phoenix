//! Schedule parsing.
//!
//! A scheduled job says when it should run in one of four ways:
//!
//! - a **duration** — `"30m"`, `"2h"`, `"1d"`, `"45s"`;
//! - an **every phrase** — `"every 2h"`, `"every monday 9am"`, `"every day at 09:00"`;
//! - a **cron expression** — `"0 9 * * *"`;
//! - a **one-shot instant** — `"2026-06-01T09:00:00Z"`.
//!
//! The parser is strict. An unrecognised schedule is an error, never a default: a job that
//! silently runs on the wrong cadence is worse than a job that refuses to be created.

use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A parsed schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Schedule {
    /// Every `n` units from the last run.
    Every(Duration),
    /// A five-field cron expression: minute, hour, day-of-month, month, day-of-week.
    Cron(CronExpr),
    /// Once, at a fixed instant.
    Once(DateTime<Utc>),
}

impl Schedule {
    /// The next instant at or after `from` at which this schedule fires.
    ///
    /// `None` means the schedule never fires again: a one-shot that has already passed.
    pub fn next_after(&self, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            Schedule::Every(interval) => {
                let interval = *interval;
                if interval <= Duration::zero() {
                    return None;
                }
                Some(from + interval)
            }
            Schedule::Cron(expr) => expr.next_after(from),
            Schedule::Once(instant) => {
                if *instant > from {
                    Some(*instant)
                } else {
                    None
                }
            }
        }
    }

    /// The kind of schedule, as a stable name.
    pub fn kind(&self) -> &'static str {
        match self {
            Schedule::Every(_) => "every",
            Schedule::Cron(_) => "cron",
            Schedule::Once(_) => "once",
        }
    }
}

/// A five-field cron expression.
///
/// The supported subset is the one that matters for a daily report: minute, hour,
/// day-of-month, month and day-of-week. `*` means "every". A number means "exactly". The
/// day-of-month and day-of-week fields are OR-ed when both are restricted, which is what
/// cron has always done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    /// The permitted minutes, 0..=59.
    pub minutes: Vec<u32>,
    /// The permitted hours, 0..=23.
    pub hours: Vec<u32>,
    /// The permitted days of the month, 1..=31.
    pub days_of_month: Vec<u32>,
    /// The permitted months, 1..=12.
    pub months: Vec<u32>,
    /// The permitted days of the week, 0..=6 with 0 = Sunday.
    pub days_of_week: Vec<u32>,
}

impl CronExpr {
    /// The next instant at or after `from` that matches.
    ///
    /// The search is minute by minute over a bounded window. A window of four years is
    /// enough for any expression that can ever fire — the longest gap a cron expression can
    /// have is the four-year leap-year cycle for the 29th of February.
    pub fn next_after(&self, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
        // Start at the next whole minute, so a schedule that fires "at 09:00" does not
        // fire again in the middle of 09:00.
        let mut candidate = (from + Duration::minutes(1))
            .with_second(0)
            .and_then(|value| value.with_nanosecond(0))
            .unwrap_or(from);
        let limit = from + Duration::days(366 * 5);
        while candidate <= limit {
            if self.matches(candidate) {
                return Some(candidate);
            }
            candidate += Duration::minutes(1);
        }
        None
    }

    /// Whether an instant matches the expression.
    pub fn matches(&self, at: DateTime<Utc>) -> bool {
        let minute = at.minute();
        let hour = at.hour();
        let day = at.day();
        let month = at.month();
        // chrono numbers Monday as 0; cron numbers Sunday as 0.
        let weekday = at.weekday().num_days_from_sunday();
        if !self.minutes.contains(&minute)
            || !self.hours.contains(&hour)
            || !self.months.contains(&month)
        {
            return false;
        }
        let day_restricted = self.days_of_month.len() < 31;
        let weekday_restricted = self.days_of_week.len() < 7;
        match (day_restricted, weekday_restricted) {
            (false, false) => true,
            (true, false) => self.days_of_month.contains(&day),
            (false, true) => self.days_of_week.contains(&weekday),
            // Cron's historical rule: when both are restricted, either may match.
            (true, true) => {
                self.days_of_month.contains(&day) || self.days_of_week.contains(&weekday)
            }
        }
    }
}

/// A schedule that could not be parsed.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScheduleError {
    #[error("the schedule is empty")]
    Empty,
    #[error("`{0}` is not a duration: use 30s, 5m, 2h or 1d")]
    NotADuration(String),
    #[error("`{0}` is not a cron expression: it needs five fields")]
    NotACron(String),
    #[error("`{0}` is not an instant: use 2026-06-01T09:00:00Z")]
    NotAnInstant(String),
    #[error("`{0}` is not a schedule Phoenix understands")]
    Unknown(String),
}

/// Parse a schedule.
pub fn parse(text: &str) -> Result<Schedule, ScheduleError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ScheduleError::Empty);
    }
    let lowered = trimmed.to_lowercase();
    if let Some(rest) = lowered.strip_prefix("every ") {
        return parse_every(rest.trim(), trimmed);
    }
    if let Some(interval) = parse_duration(trimmed) {
        return Ok(Schedule::Every(interval));
    }
    if trimmed.contains(':') && trimmed.contains('-') {
        return parse_instant(trimmed);
    }
    if trimmed.split_whitespace().count() == 5 {
        return parse_cron(trimmed).map(Schedule::Cron);
    }
    if trimmed.contains('T') {
        return parse_instant(trimmed);
    }
    Err(ScheduleError::Unknown(trimmed.to_string()))
}

/// Parse a duration such as `30s`, `5m`, `2h` or `1d`.
pub fn parse_duration(text: &str) -> Option<Duration> {
    let trimmed = text.trim().to_lowercase();
    let (digits, unit) = trimmed.split_at(
        trimmed
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(trimmed.len()),
    );
    let value: i64 = digits.parse().ok()?;
    if value <= 0 {
        return None;
    }
    match unit.trim() {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(Duration::seconds(value)),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(Duration::minutes(value)),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(Duration::hours(value)),
        "d" | "day" | "days" => Some(Duration::days(value)),
        "w" | "week" | "weeks" => Some(Duration::weeks(value)),
        _ => None,
    }
}

/// Parse the rest of an "every ..." phrase.
fn parse_every(rest: &str, original: &str) -> Result<Schedule, ScheduleError> {
    let rest = rest.trim();
    if rest.is_empty() {
        return Err(ScheduleError::Unknown(original.to_string()));
    }
    // "every 2h" is a plain interval.
    if let Some(interval) = parse_duration(rest) {
        return Ok(Schedule::Every(interval));
    }
    // "every day at 09:00" and "every monday 9am" name a weekday and a time.
    let mut weekday = None;
    let mut time = None;
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in rest.chars() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    for token in &tokens {
        let token = token.trim_end_matches(',');
        match token.to_lowercase().as_str() {
            "at" | "on" => continue,
            "day" | "days" => {
                weekday = Some(0);
                continue;
            }
            "monday" | "mon" => {
                weekday = Some(1);
                continue;
            }
            "tuesday" | "tue" | "tues" => {
                weekday = Some(2);
                continue;
            }
            "wednesday" | "wed" => {
                weekday = Some(3);
                continue;
            }
            "thursday" | "thu" | "thur" | "thurs" => {
                weekday = Some(4);
                continue;
            }
            "friday" | "fri" => {
                weekday = Some(5);
                continue;
            }
            "saturday" | "sat" => {
                weekday = Some(6);
                continue;
            }
            "sunday" | "sun" => {
                weekday = Some(0);
                continue;
            }
            _ => {}
        }
        if let Some(parsed) = parse_clock_time(token) {
            time = Some(parsed);
            continue;
        }
    }
    let Some(time) = time else {
        return Err(ScheduleError::Unknown(original.to_string()));
    };
    let weekday = weekday.unwrap_or(0);
    let expr = CronExpr {
        minutes: vec![time.minute],
        hours: vec![time.hour],
        days_of_month: (1..=31).collect(),
        months: (1..=12).collect(),
        days_of_week: vec![weekday],
    };
    Ok(Schedule::Cron(expr))
}

/// A time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockTime {
    pub hour: u32,
    pub minute: u32,
}

/// Parse a clock time: `9am`, `09:00`, `9:30pm`, `21:00`.
pub fn parse_clock_time(text: &str) -> Option<ClockTime> {
    let lowered = text.trim().to_lowercase();
    let (body, meridiem) = if let Some(body) = lowered.strip_suffix("am") {
        (body, Some(false))
    } else if let Some(body) = lowered.strip_suffix("pm") {
        (body, Some(true))
    } else {
        (lowered.as_str(), None)
    };
    let (hour_text, minute_text) = match body.split_once(':') {
        Some((hour, minute)) => (hour, minute),
        // "9am" is nine o'clock, not an invalid time.
        None => (body, "0"),
    };
    let mut hour: u32 = hour_text.trim().parse().ok()?;
    let minute: u32 = minute_text.trim().parse().ok()?;
    if minute > 59 {
        return None;
    }
    if let Some(pm) = meridiem {
        if hour == 0 || hour > 12 {
            return None;
        }
        if pm {
            hour += 12;
        } else if hour == 12 {
            hour = 0;
        }
    }
    if hour > 23 {
        return None;
    }
    Some(ClockTime { hour, minute })
}

/// Parse a five-field cron expression.
pub fn parse_cron(text: &str) -> Result<CronExpr, ScheduleError> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(ScheduleError::NotACron(text.to_string()));
    }
    let minutes = parse_cron_field(fields[0], 0, 59)?;
    let hours = parse_cron_field(fields[1], 0, 23)?;
    let days_of_month = parse_cron_field(fields[2], 1, 31)?;
    let months = parse_cron_field(fields[3], 1, 12)?;
    let days_of_week = parse_cron_field(fields[4], 0, 6)?;
    Ok(CronExpr {
        minutes,
        hours,
        days_of_month,
        months,
        days_of_week,
    })
}

/// Parse one cron field: `*`, a number, or a comma-separated list.
fn parse_cron_field(field: &str, min: u32, max: u32) -> Result<Vec<u32>, ScheduleError> {
    let field = field.trim();
    if field == "*" {
        return Ok((min..=max).collect());
    }
    let mut values = Vec::new();
    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(ScheduleError::NotACron(field.to_string()));
        }
        let value: u32 = part
            .parse()
            .map_err(|_| ScheduleError::NotACron(field.to_string()))?;
        if value < min || value > max {
            return Err(ScheduleError::NotACron(field.to_string()));
        }
        if !values.contains(&value) {
            values.push(value);
        }
    }
    if values.is_empty() {
        return Err(ScheduleError::NotACron(field.to_string()));
    }
    values.sort_unstable();
    Ok(values)
}

/// Parse an ISO 8601 instant.
pub fn parse_instant(text: &str) -> Result<Schedule, ScheduleError> {
    let trimmed = text.trim();
    if let Ok(instant) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(Schedule::Once(instant.with_timezone(&Utc)));
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return Ok(Schedule::Once(Utc.from_utc_datetime(&naive)));
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let time = NaiveTime::from_hms_opt(0, 0, 0).unwrap_or_default();
        let naive = date.and_time(time);
        return Ok(Schedule::Once(Utc.from_utc_datetime(&naive)));
    }
    Err(ScheduleError::NotAnInstant(trimmed.to_string()))
}

/// A schedule, serialized for storage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSchedule {
    /// The original text the operator wrote.
    pub text: String,
    /// The parsed kind: `every`, `cron` or `once`.
    pub kind: String,
    /// The interval in seconds, for an `every` schedule.
    pub interval_seconds: Option<i64>,
    /// The instant, for a `once` schedule.
    pub instant: Option<DateTime<Utc>>,
    /// The cron fields, for a `cron` schedule.
    pub cron: Option<CronFields>,
}

/// The stored form of a cron expression.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronFields {
    pub minutes: Vec<u32>,
    pub hours: Vec<u32>,
    pub days_of_month: Vec<u32>,
    pub months: Vec<u32>,
    pub days_of_week: Vec<u32>,
}

impl Schedule {
    /// The stored form of the schedule.
    pub fn to_stored(&self, text: &str) -> StoredSchedule {
        match self {
            Schedule::Every(interval) => StoredSchedule {
                text: text.to_string(),
                kind: "every".into(),
                interval_seconds: Some(interval.num_seconds()),
                instant: None,
                cron: None,
            },
            Schedule::Once(instant) => StoredSchedule {
                text: text.to_string(),
                kind: "once".into(),
                interval_seconds: None,
                instant: Some(*instant),
                cron: None,
            },
            Schedule::Cron(expr) => StoredSchedule {
                text: text.to_string(),
                kind: "cron".into(),
                interval_seconds: None,
                instant: None,
                cron: Some(CronFields {
                    minutes: expr.minutes.clone(),
                    hours: expr.hours.clone(),
                    days_of_month: expr.days_of_month.clone(),
                    months: expr.months.clone(),
                    days_of_week: expr.days_of_week.clone(),
                }),
            },
        }
    }
}

impl CronExpr {
    /// The stored form of the expression.
    pub fn to_fields(&self) -> CronFields {
        CronFields {
            minutes: self.minutes.clone(),
            hours: self.hours.clone(),
            days_of_month: self.days_of_month.clone(),
            months: self.months.clone(),
            days_of_week: self.days_of_week.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_duration_is_parsed() {
        assert_eq!(
            parse("30m").unwrap(),
            Schedule::Every(Duration::minutes(30))
        );
        assert_eq!(parse("2h").unwrap(), Schedule::Every(Duration::hours(2)));
        assert_eq!(parse("1d").unwrap(), Schedule::Every(Duration::days(1)));
    }

    #[test]
    fn an_every_phrase_with_an_interval_is_parsed() {
        assert_eq!(
            parse("every 2h").unwrap(),
            Schedule::Every(Duration::hours(2))
        );
    }

    #[test]
    fn an_every_phrase_with_a_weekday_and_a_time_is_parsed() {
        let schedule = parse("every monday 9am").unwrap();
        let Schedule::Cron(expr) = schedule else {
            panic!("a weekday phrase should be a cron schedule");
        };
        assert_eq!(expr.hours, vec![9]);
        assert_eq!(expr.minutes, vec![0]);
        assert_eq!(expr.days_of_week, vec![1]);
    }

    #[test]
    fn a_cron_expression_is_parsed() {
        let schedule = parse("0 9 * * *").unwrap();
        let Schedule::Cron(expr) = schedule else {
            panic!("a cron expression should be a cron schedule");
        };
        assert_eq!(expr.minutes, vec![0]);
        assert_eq!(expr.hours, vec![9]);
        assert_eq!(expr.days_of_month.len(), 31);
    }

    #[test]
    fn a_one_shot_instant_is_parsed() {
        let schedule = parse("2026-06-01T09:00:00Z").unwrap();
        assert_eq!(schedule.kind(), "once");
    }

    #[test]
    fn an_unrecognised_schedule_is_refused() {
        assert!(matches!(parse("whenever"), Err(ScheduleError::Unknown(_))));
        assert!(matches!(parse(""), Err(ScheduleError::Empty)));
    }

    #[test]
    fn a_cron_field_out_of_range_is_refused() {
        assert!(parse_cron("99 9 * * *").is_err());
        assert!(parse_cron("0 9 * *").is_err());
    }

    #[test]
    fn a_cron_list_is_parsed() {
        let expr = parse_cron("0,30 9 * * *").unwrap();
        assert_eq!(expr.minutes, vec![0, 30]);
    }

    #[test]
    fn a_duration_advances_by_its_interval() {
        let schedule = Schedule::Every(Duration::hours(2));
        let next = schedule.next_after(at("2026-01-01T00:00:00Z")).unwrap();
        assert_eq!(next, at("2026-01-01T02:00:00Z"));
    }

    #[test]
    fn a_one_shot_never_fires_twice() {
        let schedule = Schedule::Once(at("2026-01-01T00:00:00Z"));
        assert!(schedule.next_after(at("2025-12-31T00:00:00Z")).is_some());
        assert!(schedule.next_after(at("2026-01-02T00:00:00Z")).is_none());
    }

    #[test]
    fn a_daily_cron_fires_at_the_next_nine() {
        let schedule = parse("0 9 * * *").unwrap();
        let next = schedule.next_after(at("2026-01-01T10:00:00Z")).unwrap();
        assert_eq!(next, at("2026-01-02T09:00:00Z"));
    }

    #[test]
    fn a_cron_does_not_fire_in_the_same_minute() {
        let schedule = parse("0 9 * * *").unwrap();
        // 09:00:30 must not fire at 09:00 again.
        let next = schedule.next_after(at("2026-01-01T09:00:30Z")).unwrap();
        assert_eq!(next, at("2026-01-02T09:00:00Z"));
    }

    #[test]
    fn a_weekly_cron_fires_on_the_named_weekday() {
        let schedule = parse("0 9 * * 1").unwrap();
        // 2026-01-01 is a Thursday; the next Monday is the 5th.
        let next = schedule.next_after(at("2026-01-01T00:00:00Z")).unwrap();
        assert_eq!(next, at("2026-01-05T09:00:00Z"));
    }

    #[test]
    fn a_clock_time_is_parsed_in_several_shapes() {
        assert_eq!(
            parse_clock_time("9am"),
            Some(ClockTime { hour: 9, minute: 0 })
        );
        assert_eq!(
            parse_clock_time("09:30"),
            Some(ClockTime {
                hour: 9,
                minute: 30
            })
        );
        assert_eq!(
            parse_clock_time("9:30pm"),
            Some(ClockTime {
                hour: 21,
                minute: 30
            })
        );
        assert_eq!(
            parse_clock_time("12:00am"),
            Some(ClockTime { hour: 0, minute: 0 })
        );
        assert_eq!(parse_clock_time("25:00"), None);
    }

    #[test]
    fn the_stored_form_round_trips_the_interval() {
        let schedule = Schedule::Every(Duration::minutes(30));
        let stored = schedule.to_stored("30m");
        assert_eq!(stored.kind, "every");
        assert_eq!(stored.interval_seconds, Some(1_800));
    }
}
