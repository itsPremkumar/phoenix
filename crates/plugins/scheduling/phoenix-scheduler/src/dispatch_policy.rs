//! R3.4: the one pure dispatch decision for tick loops.
//!
//! `decide` answers three questions for a single occurrence: is it due now,
//! is dispatching it a catch-up (it is already late), and why. The
//! catch-up/grace semantics are the scheduler's existing ones, pinned by
//! the `Scheduler::claim_due` tests:
//!
//! - an occurrence inside the grace window after its fire instant is due;
//! - beyond the grace window it is due only when catch-up is allowed, and
//!   dispatching it then is a catch-up;
//! - with catch-up disallowed, an occurrence beyond the grace window is
//!   skipped (the caller re-arms or drops it per its own policy).
//!
//! `SchedulerConfig::catch_up_missed` maps onto `catch_up_allowed` inverted
//! at the call site (`false` claims regardless of age; `true` bounds claims
//! to the grace window) — see `Scheduler::claim_due`.

use chrono::{DateTime, Duration, Utc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchDecision {
    pub due: bool,
    pub catch_up: bool,
    pub reason: &'static str,
}

pub fn decide(
    last_run: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    next_due: DateTime<Utc>,
    catch_up_allowed: bool,
    grace: Duration,
) -> DispatchDecision {
    if let Some(last) = last_run {
        if last >= next_due {
            return DispatchDecision {
                due: false,
                catch_up: false,
                reason: "already_ran",
            };
        }
    }
    if now < next_due {
        return DispatchDecision {
            due: false,
            catch_up: false,
            reason: "not_yet_due",
        };
    }
    let lateness = now - next_due;
    if lateness <= grace {
        let catch_up = lateness > Duration::zero();
        DispatchDecision {
            due: true,
            catch_up,
            reason: if catch_up { "due_within_grace" } else { "due" },
        }
    } else if catch_up_allowed {
        DispatchDecision {
            due: true,
            catch_up: true,
            reason: "catch_up_beyond_grace",
        }
    } else {
        DispatchDecision {
            due: false,
            catch_up: false,
            reason: "missed_beyond_grace_skipped",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, second)
            .unwrap()
    }

    #[test]
    fn a_missed_one_shot_inside_the_grace_runs_late_and_outside_it_is_skipped() {
        let next = utc(2026, 12, 5, 9, 0, 0);
        assert!(
            decide(
                None,
                next + Duration::seconds(30),
                next,
                false,
                Duration::seconds(120)
            )
            .due
        );
        assert!(
            !decide(
                None,
                next + Duration::seconds(3600),
                next,
                false,
                Duration::seconds(120)
            )
            .due
        );
        assert!(
            decide(
                None,
                next + Duration::seconds(3600),
                next,
                true,
                Duration::seconds(120)
            )
            .catch_up
        );
    }

    #[test]
    fn dispatch_decision_boundaries() {
        let next = utc(2026, 12, 5, 9, 0, 0);
        let grace = Duration::seconds(120);

        // Not yet due.
        let early = decide(None, next - Duration::seconds(1), next, true, grace);
        assert!(!early.due && !early.catch_up && early.reason == "not_yet_due");

        // Exactly on time: due, not a catch-up.
        let on_time = decide(None, next, next, false, grace);
        assert!(on_time.due && !on_time.catch_up && on_time.reason == "due");

        // Exactly at the grace boundary still runs.
        let boundary = decide(None, next + grace, next, false, grace);
        assert!(boundary.due && boundary.catch_up);

        // One second past the boundary with catch-up disallowed: skipped.
        assert!(
            !decide(
                None,
                next + grace + Duration::seconds(1),
                next,
                false,
                grace
            )
            .due
        );

        // Already ran this occurrence.
        let ran = decide(Some(next), next + Duration::seconds(10), next, true, grace);
        assert!(!ran.due && ran.reason == "already_ran");

        // A previous run before the occurrence does not block dispatch.
        let previous = decide(
            Some(next - Duration::hours(1)),
            next + Duration::seconds(10),
            next,
            false,
            grace,
        );
        assert!(previous.due);
    }
}
