//! Schedule kinds for automations.
//!
//! Phoenix supports the three time-based schedule kinds the OpenClaw 2.0 reference
//! exposes for wall-clock work:
//!
//! * `at` — a one-shot timestamp.
//! * `every` — a fixed interval measured from an anchor.
//! * `cron` — a cron expression, evaluated in UTC.
//!
//! The reference's `on-exit` and `stream` kinds are *event-driven*: they need a supervised,
//! long-lived process tree that outlives a single turn. Phoenix's execution model is
//! spawn-and-kill per turn, so there is no honest equivalent and neither kind is ported.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::automations::cron::{CronError, CronExpr};

/// The largest interval a recurring automation may use (one year).
pub const MAX_INTERVAL_SECONDS: i64 = 365 * 24 * 60 * 60;

/// Errors raised while building or evaluating a schedule.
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

/// How often an automation fires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Fire once at a fixed instant.
    At {
        /// RFC 3339 timestamp in UTC.
        at: String,
    },
    /// Fire on a fixed interval measured from `anchor`.
    Every {
        /// The interval, in seconds.
        every_seconds: i64,
        /// The RFC 3339 anchor the interval is measured from.
        anchor: String,
    },
    /// Fire on a cron expression.
    Cron {
        /// The cron expression.
        expr: String,
        /// The stagger window, in seconds.
        ///
        /// `None` means the default: a recurring top-of-hour expression is staggered by
        /// [`crate::automations::cron::DEFAULT_TOP_OF_HOUR_STAGGER_SECONDS`], anything else is not
        /// staggered at all. `Some(0)` means "run exactly on schedule".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_seconds: Option<u64>,
    },
}

impl Schedule {
    /// A one-shot schedule at the given instant.
    pub fn at(instant: DateTime<Utc>) -> Self {
        Schedule::At {
            at: instant.to_rfc3339(),
        }
    }

    /// An interval schedule anchored at the given instant.
    pub fn every(every: Duration, anchor: DateTime<Utc>) -> Self {
        Schedule::Every {
            every_seconds: every.num_seconds(),
            anchor: anchor.to_rfc3339(),
        }
    }

    /// A cron schedule.
    pub fn cron(expr: &str) -> Self {
        Schedule::Cron {
            expr: expr.trim().to_string(),
            stagger_seconds: None,
        }
    }

    /// A cron schedule with an explicit stagger window.
    pub fn cron_staggered(expr: &str, stagger_seconds: u64) -> Self {
        Schedule::Cron {
            expr: expr.trim().to_string(),
            stagger_seconds: Some(stagger_seconds),
        }
    }

    /// The stagger window of this schedule, if it has one.
    ///
    /// A recurring top-of-hour expression is staggered by default, because every operator
    /// schedules their work for the top of the hour and the provider should not see a spike.
    /// Any other expression is not staggered unless the operator asked for it.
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

    /// A short human-readable description, used by the CLI and the web UI.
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

    /// The next occurrence strictly after `now`.
    ///
    /// Returns `None` for a one-shot schedule whose moment has passed, and for a cron
    /// expression with no reachable occurrence.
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
                if every < 1 || every > MAX_INTERVAL_SECONDS {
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

    /// Validate the schedule without needing a reference time.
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
}
