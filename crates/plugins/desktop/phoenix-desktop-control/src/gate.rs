//! Repeat guard: blocks the fourth identical action in a row.
//!
//! The guard is the owner's loop-breaker for an agent that keeps proposing the
//! same click. It is deliberately stateful and lives inside the owner task, so
//! no concurrent caller can interleave two streaks.

use phoenix_desktop_types::{Action, Target, Update};

/// Number of consecutive identical actions at which the guard blocks.
const REPEAT_LIMIT: usize = 4;

/// Normalized distance within which two clicks count as the same click.
const CLICK_TOLERANCE: f64 = 0.008;

/// Blocks the fourth identical action in a row.
///
/// Two clicks are identical when their button and count match and both point
/// targets lie within 0.008 normalized units of each other on each axis.
/// Every other update is identical only when it is exactly equal.
#[derive(Debug, Default)]
pub struct RepeatGuard {
    last: Option<Update>,
    streak: usize,
}

impl RepeatGuard {
    /// Create an empty guard.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record `update` and report whether it has repeated too often.
    ///
    /// Returns `true` on the fourth consecutive identical update; the caller
    /// must then refuse the action. Any different update restarts the streak.
    pub fn blocks(&mut self, update: &Update) -> bool {
        if self
            .last
            .as_ref()
            .is_some_and(|last| identical(last, update))
        {
            self.streak = self.streak.saturating_add(1);
        } else {
            self.streak = 1;
        }
        self.last = Some(update.clone());
        self.streak >= REPEAT_LIMIT
    }

    /// Forget the streak, for example after the session was paused.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// True when `a` and `b` are the same action within the click tolerance.
fn identical(a: &Update, b: &Update) -> bool {
    match (a, b) {
        (
            Update::Ready(Action::Click {
                target: Target::Point(a),
                button: a_button,
                count: a_count,
            }),
            Update::Ready(Action::Click {
                target: Target::Point(b),
                button: b_button,
                count: b_count,
            }),
        ) => {
            a_button == b_button
                && a_count == b_count
                && (a.x - b.x).abs() <= CLICK_TOLERANCE
                && (a.y - b.y).abs() <= CLICK_TOLERANCE
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::RepeatGuard;
    use phoenix_desktop_types::{Action, MouseButton, NormPoint, Target, Update};

    fn click(x: f64, y: f64, button: MouseButton, count: u8) -> Update {
        Update::Ready(Action::Click {
            target: Target::Point(Box::new(NormPoint { x, y })),
            button,
            count,
        })
    }

    #[test]
    fn the_fourth_identical_click_is_blocked() {
        let mut guard = RepeatGuard::new();
        let update = click(0.5, 0.5, MouseButton::Left, 1);
        assert!(!guard.blocks(&update), "first");
        assert!(!guard.blocks(&update), "second");
        assert!(!guard.blocks(&update), "third");
        assert!(guard.blocks(&update), "fourth must be blocked");
    }

    #[test]
    fn neighboring_clicks_within_tolerance_keep_the_streak() {
        let mut guard = RepeatGuard::new();
        for step in 0..4 {
            let offset = f64::from(step) * 0.004;
            let blocked = guard.blocks(&click(0.25 + offset, 0.5 - offset, MouseButton::Left, 1));
            assert_eq!(blocked, step == 3, "step {step}");
        }
    }

    #[test]
    fn a_different_update_restarts_the_streak() {
        let mut guard = RepeatGuard::new();
        let original = click(0.5, 0.5, MouseButton::Left, 1);
        for _ in 0..3 {
            assert!(!guard.blocks(&original));
        }
        assert!(!guard.blocks(&click(0.5, 0.5, MouseButton::Right, 1)));
        assert!(!guard.blocks(&original));
    }

    #[test]
    fn identical_non_click_updates_are_blocked_on_the_fourth() {
        let mut guard = RepeatGuard::new();
        let update = Update::Ready(Action::Wait { ms: 10 });
        assert!(!guard.blocks(&update));
        assert!(!guard.blocks(&update));
        assert!(!guard.blocks(&update));
        assert!(guard.blocks(&update));
    }

    #[test]
    fn reset_clears_the_streak() {
        let mut guard = RepeatGuard::new();
        let update = click(0.5, 0.5, MouseButton::Left, 1);
        for _ in 0..3 {
            assert!(!guard.blocks(&update));
        }
        guard.reset();
        assert!(!guard.blocks(&update));
    }
}
