use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::automations::cron::{CronError, CronExpr};

pub const MAX_INTERVAL_SECONDS: i64 = 365 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    #[error("a one-shot schedule needs a timestamp in the future")]
    OneShotInThePast,
    #[error(
        "an interval schedule must be at least 1 second and at most {MAX_INTERVAL_SECONDS} seconds"
    )]
    IntervalOutOfRange,
    #[error("an interval schedule needs an anchor")]
    MissingAnchor,
    #[error(transparent)]
    Cron(#[from] CronError),
    #[error("a cron expression has no occurrence within the search horizon")]
    CronUnreachable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    At {
        at: String,
    },
    Every {
        every_seconds: i64,
        anchor: String,
    },
    Cron {
        expr: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_seconds: Option<u64>,
    },
}

impl Schedule {
    pub fn at(instant: DateTime<Utc>) -> Self {
        Schedule::At {
            at: instant.to_rfc3339(),
        }
    }

    pub fn every(every: Duration, anchor: DateTime<Utc>) -> Self {
        Schedule::Every {
            every_seconds: every.num_seconds(),
            anchor: anchor.to_rfc3339(),
        }
    }

    pub fn cron(expr: &str) -> Self {
        Schedule::Cron {
            expr: expr.trim().to_string(),
            stagger_seconds: None,
        }
    }

    pub fn cron_staggered(expr: &str, stagger_seconds: u64) -> Self {
        Schedule::Cron {
            expr: expr.trim().to_string(),
            stagger_seconds: Some(stagger_seconds),
        }
    }

    pub fn stagger_window(&self) -> Option<Duration> {
        match self {
            Schedule::Cron {
                expr,
                stagger_seconds,
            } => {
                if let Some(seconds) = stagger_seconds {
                    return Some(Duration::seconds(*seconds as i64));
                }
                if crate::automations::cron::is_recurring_top_of_hour(expr) {
                    return Some(Duration::seconds(
                        crate::automations::cron::DEFAULT_TOP_OF_HOUR_STAGGER_SECONDS as i64,
                    ));
                }
                None
            }
            _ => None,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Schedule::At { at } => format!("once at {at}"),
            Schedule::Every {
                every_seconds,
                anchor,
            } => format!("every {every_seconds}s from {anchor}"),
            Schedule::Cron { expr, .. } => match self.stagger_window() {
                Some(window) if !window.is_zero() => {
                    format!(
                        "cron {expr} (UTC, staggered up to {}s)",
                        window.num_seconds()
                    )
                }
                _ => format!("cron {expr} (UTC)"),
            },
        }
    }

    pub fn next_after(&self, now: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, ScheduleError> {
        match self {
            Schedule::At { at } => {
                let instant = parse_instant(at)?;
                if instant > now {
                    Ok(Some(instant))
                } else {
                    Ok(None)
                }
            }
            Schedule::Every {
                every_seconds,
                anchor,
            } => {
                let every = *every_seconds;
                if !(1..=MAX_INTERVAL_SECONDS).contains(&every) {
                    return Err(ScheduleError::IntervalOutOfRange);
                }
                let anchor = parse_instant(anchor)?;
                if now < anchor {
                    return Ok(Some(anchor));
                }
                let elapsed = now - anchor;
                let steps = elapsed.num_seconds() / every + 1;
                Ok(Some(anchor + Duration::seconds(steps * every)))
            }
            Schedule::Cron { expr, .. } => {
                let parsed = CronExpr::parse(expr)?;
                Ok(parsed.next_after(now))
            }
        }
    }

    pub fn validate(&self) -> Result<(), ScheduleError> {
        match self {
            Schedule::At { at } => {
                parse_instant(at)?;
                Ok(())
            }
            Schedule::Every {
                every_seconds,
                anchor,
            } => {
                if *every_seconds < 1 || *every_seconds > MAX_INTERVAL_SECONDS {
                    return Err(ScheduleError::IntervalOutOfRange);
                }
                parse_instant(anchor)?;
                Ok(())
            }
            Schedule::Cron { expr, .. } => {
                CronExpr::parse(expr)?;
                Ok(())
            }
        }
    }
}

fn parse_instant(value: &str) -> Result<DateTime<Utc>, ScheduleError> {
    DateTime::parse_from_rfc3339(value.trim())
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| {
            ScheduleError::Cron(CronError::InvalidValue {
                field: "timestamp",
                value: value.to_string(),
                reason: "expected an RFC 3339 timestamp".into(),
            })
        })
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
    fn a_one_shot_schedule_fires_once() {
        let schedule = Schedule::at(at("2026-03-01T09:00:00Z"));
        assert_eq!(
            schedule.next_after(at("2026-03-01T08:00:00Z")).unwrap(),
            Some(at("2026-03-01T09:00:00Z"))
        );
        assert_eq!(
            schedule.next_after(at("2026-03-01T09:00:00Z")).unwrap(),
            None
        );
    }

    #[test]
    fn an_interval_schedule_is_measured_from_its_anchor() {
        let schedule = Schedule::every(Duration::minutes(30), at("2026-03-01T00:00:00Z"));
        assert_eq!(
            schedule.next_after(at("2026-03-01T00:00:00Z")).unwrap(),
            Some(at("2026-03-01T00:30:00Z"))
        );
        assert_eq!(
            schedule.next_after(at("2026-03-01T00:45:00Z")).unwrap(),
            Some(at("2026-03-01T01:00:00Z"))
        );
    }

    #[test]
    fn an_interval_before_its_anchor_waits_for_the_anchor() {
        let schedule = Schedule::every(Duration::minutes(5), at("2026-03-01T00:00:00Z"));
        assert_eq!(
            schedule.next_after(at("2026-02-28T23:00:00Z")).unwrap(),
            Some(at("2026-03-01T00:00:00Z"))
        );
    }

    #[test]
    fn a_cron_schedule_reports_its_next_occurrence() {
        let schedule = Schedule::cron("0 7 * * *");
        assert_eq!(
            schedule.next_after(at("2026-03-01T00:00:00Z")).unwrap(),
            Some(at("2026-03-01T07:00:00Z"))
        );
    }

    #[test]
    fn out_of_range_intervals_are_refused() {
        let schedule = Schedule::Every {
            every_seconds: 0,
            anchor: "2026-03-01T00:00:00Z".into(),
        };
        assert_eq!(
            schedule.validate().unwrap_err(),
            ScheduleError::IntervalOutOfRange
        );
    }

    #[test]
    fn an_invalid_cron_expression_is_refused() {
        let schedule = Schedule::cron("not a cron");
        assert!(matches!(
            schedule.validate().unwrap_err(),
            ScheduleError::Cron(CronError::FieldCount(_))
        ));
    }

    #[test]
    fn equiv_parser_p4_stagger() {
        let explicit = Schedule::cron_staggered("0 9 * * *", 300);
        assert_eq!(explicit.stagger_window(), Some(Duration::seconds(300)));
        assert_eq!(
            explicit.describe(),
            "cron 0 9 * * * (UTC, staggered up to 300s)"
        );

        // A recurring top-of-hour schedule is implicitly staggered.
        let top_of_hour = Schedule::cron("0 * * * *");
        assert_eq!(
            top_of_hour.stagger_window(),
            Some(Duration::seconds(
                crate::automations::cron::DEFAULT_TOP_OF_HOUR_STAGGER_SECONDS as i64
            ))
        );
        assert_eq!(Schedule::cron("0 9 * * *").stagger_window(), None);
        assert_eq!(
            Schedule::at(at("2026-03-01T09:00:00Z")).stagger_window(),
            None
        );
    }

    #[test]
    fn equiv_parser_p4_serde() {
        let schedule = Schedule::cron_staggered("0 9 * * *", 120);
        let json = serde_json::to_string(&schedule).unwrap();
        let decoded: Schedule = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, schedule);
        assert!(json.contains("\"kind\":\"cron\""));
        assert!(json.contains("\"stagger_seconds\":120"));

        let plain: Schedule =
            serde_json::from_str(r#"{"kind":"cron","expr":"0 9 * * *"}"#).unwrap();
        assert_eq!(plain, Schedule::cron("0 9 * * *"));
        assert_eq!(plain.stagger_window(), None);

        let every = Schedule::every(Duration::minutes(30), at("2026-03-01T00:00:00Z"));
        let decoded: Schedule =
            serde_json::from_str(&serde_json::to_string(&every).unwrap()).unwrap();
        assert_eq!(decoded, every);
    }
}
