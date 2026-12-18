use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use phoenix_scheduler_cron::cron::CronSchedule;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Schedule {
    Every(Duration),
    Cron(CronExpr),
    Once(DateTime<Utc>),
}

impl Schedule {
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

    pub fn kind(&self) -> &'static str {
        match self {
            Schedule::Every(_) => "every",
            Schedule::Cron(_) => "cron",
            Schedule::Once(_) => "once",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    pub minutes: Vec<u32>,
    pub hours: Vec<u32>,
    pub days_of_month: Vec<u32>,
    pub months: Vec<u32>,
    pub days_of_week: Vec<u32>,
}

impl CronExpr {
    pub fn next_after(&self, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.to_canonical()?.next_after(from)
    }

    pub fn matches(&self, at: DateTime<Utc>) -> bool {
        self.to_canonical()
            .is_some_and(|schedule| schedule.matches(at))
    }

    /// R3.2 delegation: this legacy type keeps its field vectors and its
    /// day-of-week numbering (0 = Sunday … 6 = Saturday), but next-fire and
    /// matching are computed by the canonical `CronSchedule` in UTC. A full
    /// day-of-month/day-of-week vector becomes `*`, which matches the old
    /// length-based restricted inference exactly. Unrepresentable vectors
    /// (empty or out of range) yield `None`, preserving the old
    /// never-matching outcome.
    fn to_canonical(&self) -> Option<CronSchedule> {
        let minutes = canonical_field(&self.minutes, 0, 59)?;
        let hours = canonical_field(&self.hours, 0, 23)?;
        let days_of_month = canonical_field(&self.days_of_month, 1, 31)?;
        let months = canonical_field(&self.months, 1, 12)?;
        let days_of_week = canonical_weekday_field(&self.days_of_week)?;
        CronSchedule::parse(
            &format!("{minutes} {hours} {days_of_month} {months} {days_of_week}"),
            "UTC",
        )
        .ok()
    }
}

/// Render a legacy field vector as a canonical cron field: the full range
/// becomes `*`; anything else becomes a sorted, de-duplicated list.
fn canonical_field(values: &[u32], min: u32, max: u32) -> Option<String> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<u32> = values.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted == (min..=max).collect::<Vec<u32>>() {
        return Some("*".to_string());
    }
    Some(
        sorted
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(","),
    )
}

/// Like [`canonical_field`] for the day-of-week vector, shifting legacy
/// numbering (0 = Sunday) into canonical numbering (1 = Sunday).
fn canonical_weekday_field(values: &[u32]) -> Option<String> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<u32> = values.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted == (0..=6).collect::<Vec<u32>>() {
        return Some("*".to_string());
    }
    Some(
        sorted
            .iter()
            .map(|value| (value + 1).to_string())
            .collect::<Vec<_>>()
            .join(","),
    )
}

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
    // A bare YYYY-MM-DD is a valid date-only instant; parse_instant supports
    // it, but the dispatch used to require a ':' or 'T' to get here.
    if trimmed.len() == 10 && trimmed.chars().filter(|c| *c == '-').count() == 2 {
        if let Ok(schedule) = parse_instant(trimmed) {
            return Ok(schedule);
        }
    }
    if trimmed.split_whitespace().count() == 5 {
        return parse_cron(trimmed).map(Schedule::Cron);
    }
    if trimmed.contains('T') {
        return parse_instant(trimmed);
    }
    Err(ScheduleError::Unknown(trimmed.to_string()))
}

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

fn parse_every(rest: &str, original: &str) -> Result<Schedule, ScheduleError> {
    let rest = rest.trim();
    if rest.is_empty() {
        return Err(ScheduleError::Unknown(original.to_string()));
    }
    if let Some(interval) = parse_duration(rest) {
        return Ok(Schedule::Every(interval));
    }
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
            // "every day" must stay unrestricted. Setting weekday 0 made the
            // natural-language daily schedule fire only on Sundays.
            "day" | "days" => continue,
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
    // No explicit weekday means every day: a full 7-element list is the
    // wildcard in matches(), unlike a 1-element list which restricts.
    let days_of_week = weekday
        .map(|w| vec![w])
        .unwrap_or_else(|| (0..=6).collect());
    let expr = CronExpr {
        minutes: vec![time.minute],
        hours: vec![time.hour],
        days_of_month: (1..=31).collect(),
        months: (1..=12).collect(),
        days_of_week,
    };
    Ok(Schedule::Cron(expr))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockTime {
    pub hour: u32,
    pub minute: u32,
}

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

pub fn parse_cron(text: &str) -> Result<CronExpr, ScheduleError> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(ScheduleError::NotACron(text.to_string()));
    }
    // R3.2: parsing delegates to the canonical engine. Only the day-of-week
    // field is translated (legacy 0 = Sunday → canonical 1 = Sunday) so
    // stored expressions keep their meaning; numeric range/list/step values
    // shift with it, while `*` and weekday names pass through unchanged.
    let day_of_week = translate_legacy_weekday_field(fields[4]);
    let expression = format!(
        "{} {} {} {} {}",
        fields[0], fields[1], fields[2], fields[3], day_of_week
    );
    let schedule = CronSchedule::parse(&expression, "UTC")
        .map_err(|_| ScheduleError::NotACron(text.to_string()))?;
    Ok(CronExpr {
        minutes: schedule.minutes(),
        hours: schedule.hours(),
        days_of_month: schedule.days_of_month(),
        months: schedule.months(),
        days_of_week: schedule
            .days_of_week()
            .iter()
            .map(|value| value - 1)
            .collect(),
    })
}

/// Shift numeric day-of-week tokens from legacy numbering (0 = Sunday …
/// 6 = Saturday) to canonical numbering (1 = Sunday … 7 = Saturday).
/// `*` and weekday names are left alone; step counts are untouched.
fn translate_legacy_weekday_field(field: &str) -> String {
    fn shift(token: &str) -> String {
        match token.trim().parse::<u32>() {
            Ok(value) => (value + 1).to_string(),
            Err(_) => token.to_string(),
        }
    }
    field
        .split(',')
        .map(|item| {
            let (base, step) = match item.split_once('/') {
                Some((base, step)) => (base, Some(step)),
                None => (item, None),
            };
            let translated = if base == "*" || base == "?" {
                base.to_string()
            } else if let Some((from, to)) = base.split_once('-') {
                format!("{}-{}", shift(from), shift(to))
            } else {
                shift(base)
            };
            match step {
                Some(step) => format!("{translated}/{step}"),
                None => translated,
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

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

/// The schedule a stored job row represents.
///
/// Rows written by the current code carry the parsed fields next to the
/// display text (`schedule_cron` as JSON, `schedule_interval_seconds`,
/// `schedule_instant`). Older `job_...` rows only have the text (`0 4 * * 0`,
/// `every 3600 seconds`) or use the legacy `interval` kind name, so every form
/// is accepted here. `None` means the stored data cannot be understood.
pub fn from_stored(
    kind: &str,
    text: &str,
    interval_seconds: Option<i64>,
    instant: Option<&str>,
    cron: Option<&str>,
) -> Option<Schedule> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "cron" => cron_expr_from_stored(cron)
            .or_else(|| cron_expr_from_text(text))
            .map(Schedule::Cron),
        "every" | "interval" => interval_seconds
            .filter(|seconds| *seconds > 0)
            .map(|seconds| Schedule::Every(Duration::seconds(seconds)))
            .or_else(|| parse(text).ok()),
        "once" | "at" | "one-shot" | "one_shot" => instant
            .and_then(|raw| parse_instant(raw).ok())
            .or_else(|| parse(text).ok()),
        _ => parse(text).ok(),
    }
}

/// Read a stored cron column: newer rows hold [`CronFields`] JSON, some hold a
/// JSON string, and older rows hold the raw expression (`0 4 * * 0`).
fn cron_expr_from_stored(raw: Option<&str>) -> Option<CronExpr> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(fields) = serde_json::from_str::<CronFields>(raw) {
        return Some(fields.to_expr());
    }
    if let Ok(text) = serde_json::from_str::<String>(raw) {
        return cron_expr_from_text(&text).or_else(|| cron_expr_from_text(raw));
    }
    cron_expr_from_text(raw)
}

fn cron_expr_from_text(text: &str) -> Option<CronExpr> {
    match parse(text) {
        Ok(Schedule::Cron(expr)) => Some(expr),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSchedule {
    pub text: String,
    pub kind: String,
    pub interval_seconds: Option<i64>,
    pub instant: Option<DateTime<Utc>>,
    pub cron: Option<CronFields>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronFields {
    pub minutes: Vec<u32>,
    pub hours: Vec<u32>,
    pub days_of_month: Vec<u32>,
    pub months: Vec<u32>,
    pub days_of_week: Vec<u32>,
}

impl Schedule {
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

impl CronFields {
    pub fn to_expr(&self) -> CronExpr {
        CronExpr {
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
        let next = schedule.next_after(at("2026-01-01T09:00:30Z")).unwrap();
        assert_eq!(next, at("2026-01-02T09:00:00Z"));
    }

    #[test]
    fn a_weekly_cron_fires_on_the_named_weekday() {
        let schedule = parse("0 9 * * 1").unwrap();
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

    #[test]
    fn equiv_parser_p2_natural_language() {
        let Schedule::Cron(expr) = parse("every monday 9am").unwrap() else {
            panic!("a weekday phrase should be a cron schedule");
        };
        assert_eq!(expr.hours, vec![9]);
        assert_eq!(expr.minutes, vec![0]);
        assert_eq!(expr.days_of_week, vec![1]);

        // No named weekday means every day, not Sunday only.
        let Schedule::Cron(daily) = parse("every day at 9am").unwrap() else {
            panic!("a daily phrase should be a cron schedule");
        };
        assert_eq!(daily.days_of_week.len(), 7);

        assert_eq!(
            parse("every 2h").unwrap(),
            Schedule::Every(Duration::hours(2))
        );
    }

    #[test]
    fn equiv_parser_p2_clock_shapes() {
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

        let Schedule::Cron(expr) = parse("every friday 9:30pm").unwrap() else {
            panic!("a clock phrase should be a cron schedule");
        };
        assert_eq!(expr.hours, vec![21]);
        assert_eq!(expr.minutes, vec![30]);
        assert_eq!(expr.days_of_week, vec![5]);
    }

    #[test]
    fn the_legacy_parser_delegates_to_the_canonical_engine() {
        // R3.2: steps and ranges the old list-only parser refused now parse
        // through CronSchedule, with legacy day-of-week numbering preserved
        // (0 = Sunday .. 6 = Saturday) at this API boundary.
        let every_five = parse_cron("*/5 * * * *").unwrap();
        assert_eq!(
            every_five.next_after(at("2026-01-01T00:00:00Z")),
            Some(at("2026-01-01T00:05:00Z"))
        );

        // 1-5 stays Monday-Friday in legacy numbering, not canonical Sun-Thu.
        let weekdays = parse_cron("0 9 * * 1-5").unwrap();
        assert_eq!(
            weekdays.next_after(at("2026-01-02T10:00:00Z")),
            Some(at("2026-01-05T09:00:00Z"))
        );

        // 0 stays Sunday in legacy numbering (canonical rejects 0 outright).
        let sunday = parse_cron("30 2 * * 0").unwrap();
        assert_eq!(
            sunday.next_after(at("2026-01-03T00:00:00Z")),
            Some(at("2026-01-04T02:30:00Z"))
        );
        assert!(sunday.matches(at("2026-01-04T02:30:00Z")));
        assert!(!sunday.matches(at("2026-01-05T02:30:00Z")));

        // 7 was refused by the legacy parser (max 6) and stays refused.
        assert!(parse_cron("0 9 * * 7").is_err());
    }

    #[test]
    fn equiv_parser_p2_bare_date() {
        let schedule = parse("2026-06-01").unwrap();
        assert_eq!(schedule.kind(), "once");
        assert_eq!(schedule, Schedule::Once(at("2026-06-01T00:00:00Z")));
        assert_eq!(
            schedule.next_after(at("2026-05-31T00:00:00Z")),
            Some(at("2026-06-01T00:00:00Z"))
        );
    }

    #[test]
    fn a_stored_cron_is_read_from_fields_text_and_the_display_column() {
        let from = at("2026-12-17T00:00:00Z");
        let expected = at("2026-12-20T04:00:00Z");

        // Newer rows: the parsed fields as JSON.
        let stored = parse("0 4 * * 0").unwrap().to_stored("0 4 * * 0");
        let cron_json = serde_json::to_string(&stored.cron.unwrap()).unwrap();
        let schedule = from_stored("cron", "0 4 * * 0", None, None, Some(&cron_json)).unwrap();
        assert_eq!(schedule.next_after(from), Some(expected));

        // Older rows: the raw expression in `schedule_cron`.
        let schedule = from_stored("cron", "0 4 * * 0", None, None, Some("0 4 * * 0")).unwrap();
        assert_eq!(schedule.next_after(from), Some(expected));

        // Older rows: only the display text survives.
        let schedule = from_stored("cron", "0 4 * * 0", None, None, None).unwrap();
        assert_eq!(schedule.next_after(from), Some(expected));

        // A JSON string wrapping the expression.
        let schedule = from_stored("cron", "0 4 * * 0", None, None, Some("\"0 4 * * 0\"")).unwrap();
        assert_eq!(schedule.next_after(from), Some(expected));
    }

    #[test]
    fn a_stored_interval_is_read_from_the_count_or_the_text() {
        assert_eq!(
            from_stored("interval", "every 3600 seconds", Some(3600), None, None),
            Some(Schedule::Every(Duration::hours(1)))
        );
        assert_eq!(
            from_stored("every", "every 2h", None, None, None),
            Some(Schedule::Every(Duration::hours(2)))
        );
    }

    #[test]
    fn an_unreadable_stored_schedule_is_reported_as_none() {
        assert_eq!(
            from_stored("cron", "whenever", None, None, Some("garbage")),
            None
        );
        assert_eq!(from_stored("every", "whenever", None, None, None), None);
    }
}
