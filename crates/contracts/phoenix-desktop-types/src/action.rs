//! Actions a planner can request and the primitives a driver executes.

use serde::{Deserialize, Serialize};

use crate::error::DesktopError;
use crate::geometry::NormPoint;

/// Maximum UTF-8 byte length of typed text in one [`Action::Type`].
pub const MAX_TEXT_BYTES: usize = 8192;

/// Maximum UTF-8 byte length of a key chord in one [`Action::Key`].
pub const MAX_CHORD_BYTES: usize = 64;

/// Maximum number of keys in a chord.
///
/// Keys are the non-empty `+`-separated segments, so `ctrl+shift+s` has three.
pub const MAX_CHORD_KEYS: usize = 8;

/// Maximum wait, in milliseconds, of one [`Action::Wait`].
pub const MAX_WAIT_MS: u64 = 60_000;

/// Maximum absolute scroll notches of one [`Action::Scroll`].
pub const MAX_SCROLL_NOTCHES: i32 = 100;

/// Maximum click count of one [`Action::Click`].
pub const MAX_CLICK_COUNT: u8 = 10;

/// What an action operates on.
///
/// The point payload is boxed so both variants stay close in size; the enum
/// is passed through queues and logs many times per step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A normalized point inside the capture bounds.
    Point(Box<NormPoint>),
    /// An accessibility element identifier.
    Element(u32),
}

/// Mouse button used by click, drag and button primitives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    /// Primary button.
    Left,
    /// Secondary button.
    Right,
    /// Middle button.
    Middle,
}

/// A high-level action requested by the planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// Move the pointer to a target.
    Move {
        /// Where to move.
        to: Target,
    },
    /// Click a target `count` times.
    Click {
        /// Where to click.
        target: Target,
        /// Which button to press.
        button: MouseButton,
        /// Number of clicks; must be at least one.
        count: u8,
    },
    /// Press at `from`, move to `to`, then release.
    Drag {
        /// Start of the drag.
        from: Target,
        /// End of the drag.
        to: Target,
    },
    /// Scroll at a target; positive notches scroll down.
    Scroll {
        /// Where to scroll.
        target: Target,
        /// Wheel notches; negative scrolls up.
        notches: i32,
    },
    /// Press or release a key chord such as `ctrl+s`.
    Key {
        /// Chord description understood by the driver.
        chord: String,
        /// True presses, false releases.
        down: bool,
    },
    /// Type literal text.
    Type {
        /// Text to type.
        text: String,
    },
    /// Wait without touching the desktop.
    Wait {
        /// Milliseconds to wait.
        ms: u64,
    },
}

impl Action {
    /// Check that the action is well formed before it reaches a driver.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::InvalidInput`] when a click count is zero or
    /// over [`MAX_CLICK_COUNT`], a key chord or typed text is empty or over
    /// its limit ([`MAX_CHORD_BYTES`], [`MAX_CHORD_KEYS`], [`MAX_TEXT_BYTES`]),
    /// a wait or scroll exceeds its limit ([`MAX_WAIT_MS`],
    /// [`MAX_SCROLL_NOTCHES`]), or a point target lies outside the normalized
    /// `0.0..=1.0` range.
    pub fn validate(&self) -> Result<(), DesktopError> {
        match self {
            Self::Move { to } => validate_target(to),
            Self::Click { target, count, .. } => {
                if *count == 0 {
                    return Err(DesktopError::InvalidInput(
                        "click count must be at least 1".into(),
                    ));
                }
                if *count > MAX_CLICK_COUNT {
                    return Err(DesktopError::InvalidInput(format!(
                        "click count {count} exceeds the maximum of {MAX_CLICK_COUNT}"
                    )));
                }
                validate_target(target)
            }
            Self::Drag { from, to } => {
                validate_target(from)?;
                validate_target(to)
            }
            Self::Scroll { target, notches } => {
                if !(-MAX_SCROLL_NOTCHES..=MAX_SCROLL_NOTCHES).contains(notches) {
                    return Err(DesktopError::InvalidInput(format!(
                        "scroll notches {notches} exceed the maximum magnitude of {MAX_SCROLL_NOTCHES}"
                    )));
                }
                validate_target(target)
            }
            Self::Key { chord, .. } => validate_chord(chord),
            Self::Type { text } => {
                if text.is_empty() {
                    return Err(DesktopError::InvalidInput("typed text is empty".into()));
                }
                if text.len() > MAX_TEXT_BYTES {
                    return Err(DesktopError::InvalidInput(format!(
                        "typed text is {} bytes, over the maximum of {MAX_TEXT_BYTES}",
                        text.len()
                    )));
                }
                Ok(())
            }
            Self::Wait { ms } => {
                if *ms > MAX_WAIT_MS {
                    return Err(DesktopError::InvalidInput(format!(
                        "wait {ms} ms exceeds the maximum of {MAX_WAIT_MS} ms"
                    )));
                }
                Ok(())
            }
        }
    }
}

/// Reject an empty, oversized or too-deep key chord.
fn validate_chord(chord: &str) -> Result<(), DesktopError> {
    if chord.trim().is_empty() {
        return Err(DesktopError::InvalidInput("key chord is empty".into()));
    }
    if chord.len() > MAX_CHORD_BYTES {
        return Err(DesktopError::InvalidInput(format!(
            "key chord is {} bytes, over the maximum of {MAX_CHORD_BYTES}",
            chord.len()
        )));
    }
    let keys = chord.split('+').filter(|key| !key.is_empty()).count();
    if keys > MAX_CHORD_KEYS {
        return Err(DesktopError::InvalidInput(format!(
            "key chord has {keys} keys, over the maximum of {MAX_CHORD_KEYS}"
        )));
    }
    Ok(())
}

/// Reject a point target that lies outside the normalized capture square.
fn validate_target(target: &Target) -> Result<(), DesktopError> {
    match target {
        Target::Point(point) => {
            let inside = (0.0..=1.0).contains(&point.x) && (0.0..=1.0).contains(&point.y);
            if inside {
                Ok(())
            } else {
                Err(DesktopError::InvalidInput(format!(
                    "point ({}, {}) is outside 0..=1",
                    point.x, point.y
                )))
            }
        }
        Target::Element(_) => Ok(()),
    }
}

/// A low-level input operation executed by a driver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Primitive {
    /// Move the pointer to absolute pixels.
    PointerMove {
        /// Absolute x coordinate.
        x: i32,
        /// Absolute y coordinate.
        y: i32,
    },
    /// Press or release a mouse button.
    Button {
        /// Button to change.
        button: MouseButton,
        /// True presses, false releases.
        pressed: bool,
    },
    /// Scroll the wheel by `delta` notches.
    Wheel {
        /// Wheel notches; positive scrolls down.
        delta: i32,
    },
    /// Press or release a named key.
    Key {
        /// Key name understood by the driver.
        name: String,
        /// True presses, false releases.
        pressed: bool,
    },
    /// Type literal text.
    Text {
        /// Text to type.
        text: String,
    },
}

/// A message from the control session back to the planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Update {
    /// The action was accepted and will be executed.
    Ready(Action),
    /// A driver primitive was executed for the action.
    Primitive(Primitive),
    /// The action was refused before execution.
    Refused(String),
}

#[cfg(test)]
mod tests {
    use super::{
        Action, MouseButton, Primitive, Target, Update, MAX_CHORD_BYTES, MAX_CHORD_KEYS,
        MAX_CLICK_COUNT, MAX_SCROLL_NOTCHES, MAX_TEXT_BYTES, MAX_WAIT_MS,
    };
    use crate::error::DesktopError;
    use crate::geometry::NormPoint;

    fn point(x: f64, y: f64) -> Target {
        Target::Point(Box::new(NormPoint { x, y }))
    }

    fn sample_actions() -> Vec<Action> {
        vec![
            Action::Move {
                to: point(0.25, 0.5),
            },
            Action::Click {
                target: point(0.5, 0.5),
                button: MouseButton::Left,
                count: 2,
            },
            Action::Drag {
                from: point(0.1, 0.1),
                to: Target::Element(7),
            },
            Action::Scroll {
                target: point(0.75, 0.25),
                notches: -3,
            },
            Action::Key {
                chord: "ctrl+s".into(),
                down: true,
            },
            Action::Type {
                text: "hello".into(),
            },
            Action::Wait { ms: 250 },
        ]
    }

    #[test]
    fn every_action_variant_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        for action in sample_actions() {
            let json = serde_json::to_string(&action)?;
            let back: Action = serde_json::from_str(&json)?;
            assert_eq!(back, action, "action `{json}` did not round-trip");
        }
        Ok(())
    }

    #[test]
    fn every_sample_action_validates() -> Result<(), DesktopError> {
        for action in sample_actions() {
            action.validate()?;
        }
        Ok(())
    }

    #[test]
    fn a_click_with_zero_count_is_rejected() {
        let action = Action::Click {
            target: point(0.5, 0.5),
            button: MouseButton::Left,
            count: 0,
        };
        assert!(matches!(
            action.validate(),
            Err(DesktopError::InvalidInput(_))
        ));
    }

    #[test]
    fn a_point_target_outside_the_unit_square_is_rejected() {
        let action = Action::Move {
            to: point(1.5, 0.5),
        };
        assert!(matches!(
            action.validate(),
            Err(DesktopError::InvalidInput(_))
        ));
    }

    /// Assert `action` is refused and the message names `value` and `limit`.
    fn assert_refused_naming(
        action: &Action,
        value: &str,
        limit: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match action.validate() {
            Err(DesktopError::InvalidInput(message)) => {
                assert!(
                    message.contains(value),
                    "message `{message}` does not name value `{value}`"
                );
                assert!(
                    message.contains(limit),
                    "message `{message}` does not name limit `{limit}`"
                );
                Ok(())
            }
            other => Err(format!("expected InvalidInput, got {other:?}").into()),
        }
    }

    #[test]
    fn typed_text_at_the_byte_limit_is_accepted_and_one_over_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        Action::Type {
            text: "a".repeat(MAX_TEXT_BYTES),
        }
        .validate()?;
        assert_refused_naming(
            &Action::Type {
                text: "a".repeat(MAX_TEXT_BYTES + 1),
            },
            &(MAX_TEXT_BYTES + 1).to_string(),
            &MAX_TEXT_BYTES.to_string(),
        )
    }

    #[test]
    fn typed_text_is_counted_in_bytes_not_characters() -> Result<(), Box<dyn std::error::Error>> {
        // "é" is two UTF-8 bytes, so the byte budget is exhausted while the
        // character count is still under the limit.
        let prefix = "é";
        let mut at_limit = prefix.to_string();
        at_limit.push_str(&"a".repeat(MAX_TEXT_BYTES - prefix.len()));
        assert_eq!(at_limit.len(), MAX_TEXT_BYTES);
        assert!(at_limit.chars().count() < MAX_TEXT_BYTES);
        Action::Type { text: at_limit }.validate()?;

        let mut over = prefix.to_string();
        over.push_str(&"a".repeat(MAX_TEXT_BYTES - prefix.len() + 1));
        assert_eq!(over.len(), MAX_TEXT_BYTES + 1);
        assert!(over.chars().count() <= MAX_TEXT_BYTES);
        assert_refused_naming(
            &Action::Type { text: over },
            &(MAX_TEXT_BYTES + 1).to_string(),
            &MAX_TEXT_BYTES.to_string(),
        )
    }

    #[test]
    fn a_chord_at_the_byte_limit_is_accepted_and_one_over_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        Action::Key {
            chord: "a".repeat(MAX_CHORD_BYTES),
            down: true,
        }
        .validate()?;
        assert_refused_naming(
            &Action::Key {
                chord: "a".repeat(MAX_CHORD_BYTES + 1),
                down: true,
            },
            &(MAX_CHORD_BYTES + 1).to_string(),
            &MAX_CHORD_BYTES.to_string(),
        )
    }

    #[test]
    fn a_chord_at_the_key_limit_is_accepted_and_one_over_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let chord = |keys: usize| {
            (0..keys)
                .map(|index| format!("k{index}"))
                .collect::<Vec<_>>()
                .join("+")
        };
        Action::Key {
            chord: chord(MAX_CHORD_KEYS),
            down: true,
        }
        .validate()?;
        assert_refused_naming(
            &Action::Key {
                chord: chord(MAX_CHORD_KEYS + 1),
                down: true,
            },
            &(MAX_CHORD_KEYS + 1).to_string(),
            &MAX_CHORD_KEYS.to_string(),
        )
    }

    #[test]
    fn an_empty_chord_is_still_rejected() -> Result<(), Box<dyn std::error::Error>> {
        for chord in ["", "   "] {
            assert_refused_naming(
                &Action::Key {
                    chord: chord.into(),
                    down: true,
                },
                "empty",
                "empty",
            )?;
        }
        Ok(())
    }

    #[test]
    fn wait_at_the_limit_is_accepted_and_one_over_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        Action::Wait { ms: MAX_WAIT_MS }.validate()?;
        assert_refused_naming(
            &Action::Wait {
                ms: MAX_WAIT_MS + 1,
            },
            &(MAX_WAIT_MS + 1).to_string(),
            &MAX_WAIT_MS.to_string(),
        )
    }

    #[test]
    fn scroll_at_the_limit_is_accepted_and_one_over_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        for notches in [MAX_SCROLL_NOTCHES, -MAX_SCROLL_NOTCHES] {
            Action::Scroll {
                target: point(0.5, 0.5),
                notches,
            }
            .validate()?;
        }
        for notches in [MAX_SCROLL_NOTCHES + 1, -MAX_SCROLL_NOTCHES - 1] {
            assert_refused_naming(
                &Action::Scroll {
                    target: point(0.5, 0.5),
                    notches,
                },
                &notches.to_string(),
                &MAX_SCROLL_NOTCHES.to_string(),
            )?;
        }
        Ok(())
    }

    #[test]
    fn click_at_the_limit_is_accepted_and_one_over_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        Action::Click {
            target: point(0.5, 0.5),
            button: MouseButton::Left,
            count: MAX_CLICK_COUNT,
        }
        .validate()?;
        assert_refused_naming(
            &Action::Click {
                target: point(0.5, 0.5),
                button: MouseButton::Left,
                count: MAX_CLICK_COUNT + 1,
            },
            &(MAX_CLICK_COUNT + 1).to_string(),
            &MAX_CLICK_COUNT.to_string(),
        )
    }

    #[test]
    fn primitives_and_updates_round_trip_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let primitives = vec![
            Primitive::PointerMove { x: 10, y: -20 },
            Primitive::Button {
                button: MouseButton::Right,
                pressed: true,
            },
            Primitive::Wheel { delta: 2 },
            Primitive::Key {
                name: "shift".into(),
                pressed: false,
            },
            Primitive::Text {
                text: "typed".into(),
            },
        ];
        for primitive in primitives {
            let json = serde_json::to_string(&primitive)?;
            let back: Primitive = serde_json::from_str(&json)?;
            assert_eq!(back, primitive, "primitive `{json}` did not round-trip");
        }
        let updates = vec![
            Update::Ready(Action::Wait { ms: 5 }),
            Update::Primitive(Primitive::Wheel { delta: -1 }),
            Update::Refused("stale observation".into()),
        ];
        for update in updates {
            let json = serde_json::to_string(&update)?;
            let back: Update = serde_json::from_str(&json)?;
            assert_eq!(back, update, "update `{json}` did not round-trip");
        }
        Ok(())
    }
}
