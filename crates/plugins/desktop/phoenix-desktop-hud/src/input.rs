//! Pure input mapping for the HUD surface: keys, review buttons and hit-testing.
//!
//! The window surface forwards real keyboard and mouse events here; nothing in
//! this module talks to the operating system. The mapping is deterministic so
//! the keyboard rules and the button rectangles can be tested without a
//! window, and the review card paints exactly the rectangles this module
//! hit-tests.
//!
//! Only the review currently shown on the surface can be confirmed or
//! cancelled: every mapping takes the shown review id, and an absent id makes
//! the input inert. A double Escape is the only mapping that emits
//! [`HudEvent::Stop`], which carries no id.

use phoenix_desktop_types::geometry::Rect;
use phoenix_desktop_types::hud::HudEvent;

use crate::text;

/// Horizontal padding between a review button's text and its edge, in pixels.
const BUTTON_PADDING_PX: u32 = 8;

/// Height of a review button, in pixels.
pub const BUTTON_HEIGHT_PX: u32 = 22;

/// Gap between the two review buttons, in pixels.
const BUTTON_GAP_PX: u32 = 8;

/// Margin between a review button and the review card edge, in pixels.
const BUTTON_MARGIN_PX: u32 = 8;

/// Window in which a second Escape means Stop, in milliseconds.
pub const DOUBLE_ESCAPE_WINDOW_MS: u64 = 500;

/// One clickable control of the review card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewButton {
    /// Approve the pending action.
    Confirm,
    /// Withdraw the pending action.
    Cancel,
}

impl ReviewButton {
    /// The button's text label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Confirm => "Confirm",
            Self::Cancel => "Cancel",
        }
    }
}

/// Pixel rectangles of the review card's two buttons.
///
/// The card paints these rectangles and the surface hit-tests them, so the
/// clickable area always matches what the user sees. On a card too narrow for
/// both buttons they are clamped to the card and may overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewButtons {
    confirm: Rect,
    cancel: Rect,
}

impl ReviewButtons {
    /// Lay the Confirm and Cancel buttons out inside a review card.
    #[must_use]
    pub fn layout(card: Rect) -> Self {
        let margin = i32::try_from(BUTTON_MARGIN_PX).unwrap_or(i32::MAX);
        let gap = i32::try_from(BUTTON_GAP_PX).unwrap_or(i32::MAX);
        let height = BUTTON_HEIGHT_PX.min(card.height);
        let confirm_width = button_width(ReviewButton::Confirm).min(card.width);
        let cancel_width = button_width(ReviewButton::Cancel).min(card.width);
        let top = card
            .y
            .saturating_add(i32::try_from(card.height).unwrap_or(i32::MAX))
            .saturating_sub(margin)
            .saturating_sub(i32::try_from(height).unwrap_or(i32::MAX))
            .max(card.y);
        let right = card
            .x
            .saturating_add(i32::try_from(card.width).unwrap_or(i32::MAX));
        let confirm_x = right
            .saturating_sub(margin)
            .saturating_sub(i32::try_from(confirm_width).unwrap_or(i32::MAX))
            .max(card.x);
        let cancel_x = confirm_x
            .saturating_sub(gap)
            .saturating_sub(i32::try_from(cancel_width).unwrap_or(i32::MAX))
            .max(card.x);
        Self {
            confirm: Rect {
                x: confirm_x,
                y: top,
                width: confirm_width,
                height,
            },
            cancel: Rect {
                x: cancel_x,
                y: top,
                width: cancel_width,
                height,
            },
        }
    }

    /// The rectangle of one button.
    #[must_use]
    pub const fn rect(&self, button: ReviewButton) -> Rect {
        match button {
            ReviewButton::Confirm => self.confirm,
            ReviewButton::Cancel => self.cancel,
        }
    }

    /// The button containing `(x, y)`, if any.
    ///
    /// Confirm is checked first: when a narrow card makes the buttons overlap,
    /// a click still resolves to exactly one of them.
    #[must_use]
    pub fn hit_test(&self, x: f64, y: f64) -> Option<ReviewButton> {
        if contains(self.confirm, x, y) {
            Some(ReviewButton::Confirm)
        } else if contains(self.cancel, x, y) {
            Some(ReviewButton::Cancel)
        } else {
            None
        }
    }
}

/// Width of a button: its label plus symmetric padding.
fn button_width(button: ReviewButton) -> u32 {
    text::width_px(button.label()).saturating_add(BUTTON_PADDING_PX.saturating_mul(2))
}

/// Half-open pixel containment: the right and bottom edges are outside.
fn contains(rect: Rect, x: f64, y: f64) -> bool {
    let left = f64::from(rect.x);
    let top = f64::from(rect.y);
    let right = left + f64::from(rect.width);
    let bottom = top + f64::from(rect.height);
    x >= left && x < right && y >= top && y < bottom
}

/// Keys the HUD acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudKey {
    /// Confirm the shown review.
    Enter,
    /// Cancel the shown review, or Stop on a second press.
    Escape,
}

/// Review state a key press is interpreted against.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyState {
    /// Review currently shown on the surface.
    pub review_id: Option<u64>,
    /// When the previous Escape was pressed, on the surface clock.
    pub last_escape_ms: Option<u64>,
}

/// What one key press means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// Nothing to do.
    None,
    /// Confirm the review with this id.
    Confirm(u64),
    /// Cancel the review with this id.
    Cancel(u64),
    /// Stop the session.
    Stop,
}

impl KeyAction {
    /// The HUD event this action emits, if any.
    #[must_use]
    pub fn event(self) -> Option<HudEvent> {
        match self {
            Self::None => None,
            Self::Confirm(review_id) => Some(HudEvent::Confirm(review_id)),
            Self::Cancel(review_id) => Some(HudEvent::Cancel(review_id)),
            Self::Stop => Some(HudEvent::Stop),
        }
    }
}

/// Map one key press to its action and the state for the next press.
///
/// Enter confirms only the review currently shown. Escape cancels the shown
/// review, and a second Escape within [`DOUBLE_ESCAPE_WINDOW_MS`] stops the
/// session; without a review the first Escape only arms the stop.
#[must_use]
pub fn map_key(key: HudKey, at_ms: u64, state: KeyState) -> (KeyAction, KeyState) {
    match key {
        HudKey::Enter => {
            let action = match state.review_id {
                Some(review_id) => KeyAction::Confirm(review_id),
                None => KeyAction::None,
            };
            (action, state)
        }
        HudKey::Escape => {
            let doubled = state
                .last_escape_ms
                .is_some_and(|last| at_ms.saturating_sub(last) <= DOUBLE_ESCAPE_WINDOW_MS);
            if doubled {
                (
                    KeyAction::Stop,
                    KeyState {
                        last_escape_ms: None,
                        ..state
                    },
                )
            } else {
                let action = match state.review_id {
                    Some(review_id) => KeyAction::Cancel(review_id),
                    None => KeyAction::None,
                };
                (
                    action,
                    KeyState {
                        last_escape_ms: Some(at_ms),
                        ..state
                    },
                )
            }
        }
    }
}

/// The event a left click on `button` emits for the shown review, if any.
///
/// A click is inert when no review is shown, so a stale card cannot confirm
/// anything.
#[must_use]
pub fn click_action(button: ReviewButton, review_id: Option<u64>) -> Option<HudEvent> {
    let review_id = review_id?;
    Some(match button {
        ReviewButton::Confirm => HudEvent::Confirm(review_id),
        ReviewButton::Cancel => HudEvent::Cancel(review_id),
    })
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::geometry::Rect;
    use phoenix_desktop_types::hud::HudEvent;

    use super::{
        click_action, map_key, HudKey, KeyAction, KeyState, ReviewButton, ReviewButtons,
        DOUBLE_ESCAPE_WINDOW_MS,
    };

    const CARD: Rect = Rect {
        x: 8,
        y: 100,
        width: 600,
        height: 112,
    };

    fn reviewing(review_id: u64) -> KeyState {
        KeyState {
            review_id: Some(review_id),
            last_escape_ms: None,
        }
    }

    #[test]
    fn buttons_sit_inside_the_card_with_confirm_to_the_right() {
        let buttons = ReviewButtons::layout(CARD);
        let confirm = buttons.rect(ReviewButton::Confirm);
        let cancel = buttons.rect(ReviewButton::Cancel);
        for rect in [confirm, cancel] {
            assert!(rect.x >= CARD.x);
            assert!(rect.y >= CARD.y);
            assert!(
                rect.x + i32::try_from(rect.width).unwrap_or(i32::MAX)
                    <= CARD.x + i32::try_from(CARD.width).unwrap_or(i32::MAX)
            );
            assert!(
                rect.y + i32::try_from(rect.height).unwrap_or(i32::MAX)
                    <= CARD.y + i32::try_from(CARD.height).unwrap_or(i32::MAX)
            );
        }
        assert!(cancel.x + i32::try_from(cancel.width).unwrap_or(i32::MAX) <= confirm.x);
    }

    #[test]
    fn hit_testing_matches_the_button_rectangles() {
        let buttons = ReviewButtons::layout(CARD);
        for button in [ReviewButton::Confirm, ReviewButton::Cancel] {
            let rect = buttons.rect(button);
            let inside_x = f64::from(rect.x) + 1.0;
            let inside_y = f64::from(rect.y) + 1.0;
            assert_eq!(buttons.hit_test(inside_x, inside_y), Some(button));
            // The half-open edges belong to the next pixel, never to the button.
            let right_edge = f64::from(rect.x) + f64::from(rect.width);
            assert_ne!(buttons.hit_test(right_edge, inside_y), Some(button));
            let bottom_edge = f64::from(rect.y) + f64::from(rect.height);
            assert_ne!(buttons.hit_test(inside_x, bottom_edge), Some(button));
        }
        assert_eq!(buttons.hit_test(0.0, 0.0), None);
        assert_eq!(buttons.hit_test(f64::from(CARD.x), f64::from(CARD.y)), None);
    }

    #[test]
    fn a_narrow_card_clamps_buttons_and_the_overlap_resolves_to_one() {
        let narrow = Rect {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        };
        let buttons = ReviewButtons::layout(narrow);
        assert_eq!(buttons.rect(ReviewButton::Confirm).width, 40);
        assert_eq!(buttons.rect(ReviewButton::Cancel).width, 40);
        let hit = buttons.hit_test(20.0, 10.0);
        assert_eq!(hit, Some(ReviewButton::Confirm));
    }

    #[test]
    fn duplicate_clicks_on_the_same_review_id_stay_distinct_per_button() {
        // Two buttons carry the same shown id; each click maps to its own event.
        let confirm = click_action(ReviewButton::Confirm, Some(9));
        let cancel = click_action(ReviewButton::Cancel, Some(9));
        assert_eq!(confirm, Some(HudEvent::Confirm(9)));
        assert_eq!(cancel, Some(HudEvent::Cancel(9)));
    }

    #[test]
    fn a_stale_review_id_is_ignored() {
        assert_eq!(click_action(ReviewButton::Confirm, None), None);
        assert_eq!(click_action(ReviewButton::Cancel, None), None);
    }

    #[test]
    fn enter_confirms_only_the_shown_review() {
        let (action, state) = map_key(HudKey::Enter, 0, reviewing(4));
        assert_eq!(action, KeyAction::Confirm(4));
        assert_eq!(state, reviewing(4));
        let (action, _) = map_key(HudKey::Enter, 0, KeyState::default());
        assert_eq!(action, KeyAction::None);
    }

    #[test]
    fn escape_cancels_then_a_quick_second_escape_stops() {
        let (first, state) = map_key(HudKey::Escape, 1_000, reviewing(4));
        assert_eq!(first, KeyAction::Cancel(4));
        let (second, state) = map_key(HudKey::Escape, 1_100, state);
        assert_eq!(second, KeyAction::Stop);
        assert_eq!(state.last_escape_ms, None);
    }

    #[test]
    fn a_slow_second_escape_cancels_again_instead_of_stopping() {
        let (_, state) = map_key(HudKey::Escape, 1_000, reviewing(4));
        let (second, _) = map_key(HudKey::Escape, 1_000 + DOUBLE_ESCAPE_WINDOW_MS + 1, state);
        assert_eq!(second, KeyAction::Cancel(4));
    }

    #[test]
    fn a_double_escape_without_a_review_still_stops() {
        let (first, state) = map_key(HudKey::Escape, 10, KeyState::default());
        assert_eq!(first, KeyAction::None);
        let (second, _) = map_key(HudKey::Escape, 20, state);
        assert_eq!(second, KeyAction::Stop);
    }

    #[test]
    fn key_actions_convert_to_hud_events() {
        assert_eq!(KeyAction::None.event(), None);
        assert_eq!(KeyAction::Confirm(3).event(), Some(HudEvent::Confirm(3)));
        assert_eq!(KeyAction::Cancel(3).event(), Some(HudEvent::Cancel(3)));
        assert_eq!(KeyAction::Stop.event(), Some(HudEvent::Stop));
    }
}
