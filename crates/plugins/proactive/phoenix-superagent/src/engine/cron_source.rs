//! UTC, five-field cron work source. Scheduling produces machine context, not
//! human authorization. The operator's prompt is carried unchanged on each
//! trigger; admission and per-rule accept modes still decide whether to act.
//!
//! The cursor is `{version, schedule_key, next_run_ms}`. First poll establishes
//! the next run (no surprise backfill); later polls catch up at most 32 runs and
//! retain the remaining backlog. Only successful polls advance the cursor.

use std::collections::BTreeSet;

use chrono::{DateTime, Datelike, Duration, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::gate::Addressing;
use crate::ids;
use crate::sources::{
    EnvVar, PollCtx, PollResult, ScopeRule, SourceCfg, SourcePolicyPart, ThreadKey, Trigger, Trust,
    WorkSource,
};

const MAX_CATCH_UP: usize = 32;
const MAX_PROMPT_CHARS: usize = 4_000;
const SEARCH_DAYS: i64 = 366 * 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CronSourceCfg {
    #[serde(default = "default_schedule")]
    pub schedule: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default = "default_catch_up")]
    pub max_catch_up: usize,
}

fn default_schedule() -> String {
    "0 * * * *".into()
}
fn default_enabled() -> bool {
    true
}
fn default_catch_up() -> usize {
    MAX_CATCH_UP
}

impl Default for CronSourceCfg {
    fn default() -> Self {
        Self {
            schedule: default_schedule(),
            prompt: String::new(),
            enabled: true,
            max_catch_up: default_catch_up(),
        }
    }
}

/// Numeric cron syntax: `*`, lists, inclusive ranges, and `/step`. Named
/// months/days and nicknames are rejected, not silently interpreted. Day of
/// month and weekday use conventional OR semantics when both are restricted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSchedule {
    minutes: BTreeSet<u32>,
    hours: BTreeSet<u32>,
    days: BTreeSet<u32>,
    months: BTreeSet<u32>,
    weekdays: BTreeSet<u32>,
    any_day: bool,
    any_weekday: bool,
}

impl CronSchedule {
    pub fn parse(expression: &str) -> Result<Self, String> {
        let fields: Vec<_> = expression.split_whitespace().collect();
        if fields.len() != 5 {
            return Err("cron requires five numeric fields".into());
        }
        Ok(Self {
            minutes: parse_field(fields[0], 0, 59)?,
            hours: parse_field(fields[1], 0, 23)?,
            days: parse_field(fields[2], 1, 31)?,
            months: parse_field(fields[3], 1, 12)?,
            weekdays: parse_field(fields[4], 0, 7)?
                .into_iter()
                .map(|d| d % 7)
                .collect(),
            any_day: fields[2] == "*",
            any_weekday: fields[4] == "*",
        })
    }

    fn matches_day(&self, at: DateTime<Utc>) -> bool {
        if !self.months.contains(&at.month()) {
            return false;
        }
        let dom = self.days.contains(&at.day());
        let dow = self.weekdays.contains(&at.weekday().num_days_from_sunday());
        match (self.any_day, self.any_weekday) {
            (true, true) => true,
            (true, false) => dow,
            (false, true) => dom,
            (false, false) => dom || dow,
        }
    }

    /// Strictly after `at`, at second zero. Scan dates rather than millions
    /// of minutes, with an eight-year bound including leap-day schedules.
    pub fn next_after(&self, at: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
        let start = at.date_naive();
        for offset in 0..=SEARCH_DAYS {
            let date = start
                .checked_add_signed(Duration::days(offset))
                .ok_or_else(|| "cron date is outside the supported range".to_string())?;
            let midnight = Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("midnight"));
            if !self.matches_day(midnight) {
                continue;
            }
            for &hour in &self.hours {
                for &minute in &self.minutes {
                    let next = Utc.from_utc_datetime(
                        &date
                            .and_hms_opt(hour, minute, 0)
                            .expect("validated cron hour and minute"),
                    );
                    if next > at {
                        return Ok(next);
                    }
                }
            }
        }
        Err("cron has no occurrence within eight years".into())
    }
}

fn parse_field(field: &str, min: u32, max: u32) -> Result<BTreeSet<u32>, String> {
    let invalid = || format!("invalid cron field {field:?} (expected {min}..={max})");
    let mut values = BTreeSet::new();
    for item in field.split(',') {
        let (range, step) = match item.split_once('/') {
            Some((range, step)) => (range, step.parse::<u32>().map_err(|_| invalid())?),
            None => (item, 1),
        };
        if step == 0 || step > max - min + 1 {
            return Err(invalid());
        }
        let (first, last) = if range == "*" {
            (min, max)
        } else if let Some((first, last)) = range.split_once('-') {
            (
                first.parse::<u32>().map_err(|_| invalid())?,
                last.parse::<u32>().map_err(|_| invalid())?,
            )
        } else {
            let first = range.parse::<u32>().map_err(|_| invalid())?;
            (first, if item.contains('/') { max } else { first })
        };
        if first < min || last > max || first > last {
            return Err(invalid());
        }
        values.extend((first..=last).step_by(step as usize));
    }
    if values.is_empty() {
        return Err(invalid());
    }
    Ok(values)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CronCursor {
    #[serde(default)]
    version: u8,
    #[serde(default)]
    schedule_key: String,
    #[serde(default)]
    next_run_ms: i64,
}

pub struct CronSource {
    id: String,
    cfg: CronSourceCfg,
    schedule: CronSchedule,
    schedule_key: String,
}

impl CronSource {
    pub fn new(id: impl Into<String>, cfg: CronSourceCfg) -> Result<Self, String> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err("cron source id is required".into());
        }
        if cfg.prompt.trim().is_empty() || cfg.prompt.chars().count() > MAX_PROMPT_CHARS {
            return Err("cron prompt must contain 1..=4000 characters".into());
        }
        let schedule = CronSchedule::parse(&cfg.schedule)?;
        let schedule_key = ids::key(&["cron-schedule", &id, &cfg.schedule, &cfg.prompt]);
        Ok(Self {
            id,
            cfg,
            schedule,
            schedule_key,
        })
    }

    /// Clock-injected poll for deterministic scheduling and restart tests.
    pub fn poll_at(&self, cx: &PollCtx, now_ms: i64) -> PollResult {
        match self.poll_inner(cx, now_ms) {
            Ok(result) => result,
            Err(error) => PollResult {
                poll_error: Some(error),
                ..PollResult::default()
            },
        }
    }

    fn poll_inner(&self, cx: &PollCtx, now_ms: i64) -> Result<PollResult, String> {
        if !self.cfg.enabled {
            return Ok(PollResult::default());
        }
        let now = DateTime::from_timestamp_millis(now_ms)
            .ok_or_else(|| "invalid cron clock".to_string())?;
        let stored = cx
            .cursor
            .as_deref()
            .map(serde_json::from_str::<CronCursor>)
            .transpose()
            .map_err(|_| "invalid cron cursor".to_string())?;
        let mut cursor = match stored {
            Some(cursor) if cursor.version == 1 && cursor.schedule_key == self.schedule_key => {
                cursor
            }
            Some(cursor) if cursor.version != 1 => {
                return Err("unsupported cron cursor version".into())
            }
            _ => CronCursor {
                version: 1,
                schedule_key: self.schedule_key.clone(),
                next_run_ms: self.schedule.next_after(now)?.timestamp_millis(),
            },
        };
        let mut triggers = Vec::new();
        let limit = self.cfg.max_catch_up.clamp(1, MAX_CATCH_UP);
        while cursor.next_run_ms <= now_ms && triggers.len() < limit {
            let scheduled = DateTime::from_timestamp_millis(cursor.next_run_ms)
                .ok_or_else(|| "invalid cron cursor timestamp".to_string())?;
            let native_id = format!("{}:{}", self.schedule_key, cursor.next_run_ms);
            triggers.push(Trigger {
                id: ids::key(&["cron", &self.id, &native_id]),
                source_id: self.id.clone(),
                kind: "cron".into(),
                actor: "scheduler".into(),
                actor_is_bot: true,
                addressed: Addressing::None,
                text: self.cfg.prompt.clone(),
                at: cursor.next_run_ms,
                thread_key: ThreadKey(format!("cron:{}", self.id)),
                native_id,
                trust: Trust::Machine,
                meta: json!({"schedule": self.cfg.schedule, "scheduled_for": scheduled.to_rfc3339(),
                    "user_prompt": self.cfg.prompt}),
            });
            cursor.next_run_ms = self.schedule.next_after(scheduled)?.timestamp_millis();
        }
        Ok(PollResult {
            triggers,
            next_cursor: Some(serde_json::to_string(&cursor).map_err(|e| e.to_string())?),
            poll_error: None,
        })
    }
}

#[async_trait::async_trait]
impl WorkSource for CronSource {
    fn id(&self) -> &str {
        &self.id
    }
    fn scope(&self, cfg: &SourceCfg) -> ScopeRule {
        let valid = serde_json::from_value::<CronSourceCfg>(cfg.clone())
            .map(|c| {
                c.enabled && !c.prompt.trim().is_empty() && CronSchedule::parse(&c.schedule).is_ok()
            })
            .unwrap_or(false);
        ScopeRule {
            row: "cron".into(),
            observes_all: true,
            listened: self.cfg.enabled && valid,
        }
    }
    async fn poll(&self, cx: &PollCtx) -> PollResult {
        self.poll_at(cx, Utc::now().timestamp_millis())
    }
    fn thread_of(&self, _: &Trigger) -> ThreadKey {
        ThreadKey(format!("cron:{}", self.id))
    }
    fn policy_part(&self) -> Option<SourcePolicyPart> {
        Some(SourcePolicyPart {
            bots: vec!["scheduler".into()],
            ..SourcePolicyPart::default()
        })
    }
    fn environment(&self) -> Vec<EnvVar> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(raw: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(raw)
            .unwrap()
            .with_timezone(&Utc)
    }
    fn source(schedule: &str) -> CronSource {
        CronSource::new(
            "daily",
            CronSourceCfg {
                schedule: schedule.into(),
                prompt: "Check the user's requested tests; never deploy.".into(),
                ..CronSourceCfg::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn wildcard_schedule_advances_strictly_to_the_next_minute() {
        let s = CronSchedule::parse("* * * * *").unwrap();
        assert_eq!(
            s.next_after(at("2026-11-06T12:00:00Z")).unwrap(),
            at("2026-11-06T12:01:00Z")
        );
        assert_eq!(
            s.next_after(at("2026-11-06T12:00:59Z")).unwrap(),
            at("2026-11-06T12:01:00Z")
        );
    }
    #[test]
    fn ranges_lists_and_steps_are_supported() {
        let s = CronSchedule::parse("5-20/5,45 9,17 * * 1-5").unwrap();
        assert_eq!(
            s.next_after(at("2026-11-06T09:16:00Z")).unwrap(),
            at("2026-11-06T09:20:00Z")
        );
        assert_eq!(
            s.next_after(at("2026-11-06T17:45:00Z")).unwrap(),
            at("2026-11-09T09:05:00Z")
        );
    }
    #[test]
    fn numeric_start_step_extends_to_the_field_end() {
        let s = CronSchedule::parse("10/20 * * * *").unwrap();
        assert_eq!(
            s.next_after(at("2026-11-06T12:10:00Z")).unwrap(),
            at("2026-11-06T12:30:00Z")
        );
    }
    #[test]
    fn sunday_zero_and_seven_are_equivalent() {
        let a = CronSchedule::parse("0 0 * * 0").unwrap();
        let b = CronSchedule::parse("0 0 * * 7").unwrap();
        assert_eq!(a, b);
        assert_eq!(
            a.next_after(at("2026-11-06T00:00:00Z")).unwrap(),
            at("2026-11-08T00:00:00Z")
        );
    }
    #[test]
    fn restricted_dom_and_dow_use_or_semantics() {
        let s = CronSchedule::parse("0 0 13 * 1").unwrap();
        assert_eq!(
            s.next_after(at("2026-11-06T00:00:00Z")).unwrap(),
            at("2026-11-09T00:00:00Z")
        );
        assert_eq!(
            s.next_after(at("2026-11-12T00:00:00Z")).unwrap(),
            at("2026-11-13T00:00:00Z")
        );
    }
    #[test]
    fn leap_day_and_month_boundaries_are_correct() {
        let s = CronSchedule::parse("0 0 29 2 *").unwrap();
        assert_eq!(
            s.next_after(at("2026-11-06T00:00:00Z")).unwrap(),
            at("2028-02-29T00:00:00Z")
        );
    }
    #[test]
    fn impossible_date_is_a_bounded_error() {
        assert!(CronSchedule::parse("0 0 31 2 *")
            .unwrap()
            .next_after(at("2026-01-01T00:00:00Z"))
            .is_err());
    }
    #[test]
    fn invalid_fields_are_rejected() {
        for raw in [
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "*/0 * * * *",
            "10-2 * * * *",
            "1,,2 * * * *",
            "@daily",
            "* * * * MON",
        ] {
            assert!(CronSchedule::parse(raw).is_err(), "{raw}");
        }
    }
    #[test]
    fn first_poll_only_establishes_the_cursor() {
        let s = source("* * * * *");
        let r = s.poll_at(
            &PollCtx::default(),
            at("2026-11-06T12:00:00Z").timestamp_millis(),
        );
        assert!(r.triggers.is_empty());
        let c: CronCursor = serde_json::from_str(r.next_cursor.as_ref().unwrap()).unwrap();
        assert_eq!(c.next_run_ms, at("2026-11-06T12:01:00Z").timestamp_millis());
    }
    #[test]
    fn due_run_is_machine_trusted_and_preserves_the_user_prompt() {
        let s = source("* * * * *");
        let r = s.poll_at(
            &PollCtx::default(),
            at("2026-11-06T12:00:00Z").timestamp_millis(),
        );
        let r = s.poll_at(
            &PollCtx {
                cursor: r.next_cursor,
            },
            at("2026-11-06T12:01:00Z").timestamp_millis(),
        );
        assert_eq!(r.triggers.len(), 1);
        let t = &r.triggers[0];
        assert_eq!(t.kind, "cron");
        assert_eq!(t.text, s.cfg.prompt);
        assert_eq!(t.meta["user_prompt"], s.cfg.prompt);
        assert!(t.actor_is_bot);
        assert_eq!(t.trust, Trust::Machine);
        assert_eq!(t.addressed, Addressing::None);
    }
    #[test]
    fn retry_from_the_same_cursor_has_the_same_ids() {
        let s = source("* * * * *");
        let r = s.poll_at(
            &PollCtx::default(),
            at("2026-11-06T12:00:00Z").timestamp_millis(),
        );
        let cx = PollCtx {
            cursor: r.next_cursor,
        };
        let a = s.poll_at(&cx, at("2026-11-06T12:01:00Z").timestamp_millis());
        let b = s.poll_at(&cx, at("2026-11-06T12:01:45Z").timestamp_millis());
        assert_eq!(a.triggers, b.triggers);
        assert_eq!(a.next_cursor, b.next_cursor);
    }
    #[test]
    fn advanced_cursor_never_reemits_a_run() {
        let s = source("* * * * *");
        let now = at("2026-11-06T12:00:00Z").timestamp_millis();
        let r = s.poll_at(&PollCtx::default(), now);
        let r = s.poll_at(
            &PollCtx {
                cursor: r.next_cursor,
            },
            now + 60_000,
        );
        assert!(s
            .poll_at(
                &PollCtx {
                    cursor: r.next_cursor
                },
                now + 60_000
            )
            .triggers
            .is_empty());
    }
    #[test]
    fn catch_up_is_bounded_and_retains_backlog() {
        let mut s = source("* * * * *");
        s.cfg.max_catch_up = 2;
        let now = at("2026-11-06T12:00:00Z").timestamp_millis();
        let r = s.poll_at(&PollCtx::default(), now);
        let r = s.poll_at(
            &PollCtx {
                cursor: r.next_cursor,
            },
            now + 5 * 60_000,
        );
        assert_eq!(r.triggers.len(), 2);
        let c: CronCursor = serde_json::from_str(r.next_cursor.as_ref().unwrap()).unwrap();
        assert_eq!(c.next_run_ms, now + 3 * 60_000);
        assert_eq!(
            s.poll_at(
                &PollCtx {
                    cursor: r.next_cursor
                },
                now + 5 * 60_000
            )
            .triggers
            .len(),
            2
        );
    }
    #[test]
    fn hard_catch_up_ceiling_cannot_be_raised() {
        let mut s = source("* * * * *");
        s.cfg.max_catch_up = usize::MAX;
        let now = at("2026-11-06T12:00:00Z").timestamp_millis();
        let r = s.poll_at(&PollCtx::default(), now);
        assert_eq!(
            s.poll_at(
                &PollCtx {
                    cursor: r.next_cursor
                },
                now + 100 * 60_000
            )
            .triggers
            .len(),
            MAX_CATCH_UP
        );
    }
    #[test]
    fn invalid_cursor_keeps_the_previous_cursor() {
        let s = source("* * * * *");
        let r = s.poll_at(
            &PollCtx {
                cursor: Some("not-json".into()),
            },
            0,
        );
        assert!(r.poll_error.is_some());
        assert!(r.next_cursor.is_none());
        assert!(r.triggers.is_empty());
    }
    #[test]
    fn changed_schedule_establishes_a_new_baseline() {
        let old = source("* * * * *");
        let now = at("2026-11-06T12:00:00Z").timestamp_millis();
        let r = old.poll_at(&PollCtx::default(), now);
        let new = source("0 0 * * *");
        let r = new.poll_at(
            &PollCtx {
                cursor: r.next_cursor,
            },
            now + 60_000,
        );
        assert!(r.triggers.is_empty());
        assert!(r.poll_error.is_none());
    }
    #[test]
    fn disabled_source_has_no_effects() {
        let mut s = source("* * * * *");
        s.cfg.enabled = false;
        assert_eq!(s.poll_at(&PollCtx::default(), 0), PollResult::default());
    }
    #[test]
    fn config_defaults_are_readable_but_empty_prompt_cannot_activate() {
        let cfg: CronSourceCfg = serde_json::from_value(json!({})).unwrap();
        assert_eq!(cfg, CronSourceCfg::default());
        assert!(CronSource::new("x", cfg).is_err());
        assert!(CronSource::new("", source("* * * * *").cfg).is_err());
    }
    #[test]
    fn scope_validation_disables_bad_configs() {
        let s = source("* * * * *");
        assert!(
            !s.scope(&json!({"schedule":"bad", "prompt":"check"}))
                .listened
        );
        assert!(s.scope(&serde_json::to_value(&s.cfg).unwrap()).listened);
        assert_eq!(s.thread_of(&Trigger::default()).as_str(), "cron:daily");
        assert!(s.policy_part().unwrap().allowed.is_empty());
    }
}
