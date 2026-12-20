//! HUD scenes: the annotations and review prompt shown on the overlay.

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::error::OverlayError;
use crate::geometry::{NormPoint, Rect};

/// One annotation drawn on the HUD.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverlayShape {
    /// A circle around a target.
    Circle {
        /// Center in normalized capture space.
        center: NormPoint,
        /// Radius in pixels.
        radius_px: f64,
    },
    /// A rectangle outline.
    Box {
        /// Rectangle in virtual-desktop pixels.
        bounds: Rect,
    },
    /// An arrow between two normalized points.
    Arrow {
        /// Tail of the arrow.
        from: NormPoint,
        /// Head of the arrow.
        to: NormPoint,
    },
    /// A text label.
    Label {
        /// Anchor point in normalized capture space.
        at: NormPoint,
        /// Text to render.
        text: String,
    },
}

/// A pending local review shown on the HUD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPrompt {
    /// Identifier the confirm or cancel event must carry.
    pub review_id: u64,
    /// One-line description of the action awaiting review.
    pub summary: String,
    /// Optional deadline in milliseconds from presentation.
    pub deadline_ms: Option<u64>,
}

/// Non-annotation HUD content.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HudContext {
    /// Short status line.
    pub status_text: String,
    /// Pending review prompt, if any.
    pub review: Option<ReviewPrompt>,
    /// Where the review's target is, in normalized space.
    pub review_target: Option<NormPoint>,
}

/// Everything the HUD should display for one frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HudScene {
    /// Screen region the scene is laid out for.
    pub bounds: Rect,
    /// Annotation shapes to draw.
    pub shapes: Vec<OverlayShape>,
    /// Status and review content.
    pub context: HudContext,
}

impl HudScene {
    /// Remove the annotation shapes while keeping the context and review.
    pub fn clear_annotations(&mut self) {
        self.shapes.clear();
    }
}

/// One event emitted by the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudEvent {
    /// The user confirmed the review with this id.
    Confirm(u64),
    /// The user cancelled the review with this id.
    Cancel(u64),
    /// The user pressed stop.
    Stop,
}

/// The native overlay the control session draws through.
pub trait Hud: Send + Sync {
    /// Present one scene, replacing whatever is shown.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] when the overlay cannot render.
    fn present(&self, scene: HudScene) -> Result<(), OverlayError>;

    /// Subscribe to HUD events (confirm, cancel, stop).
    ///
    /// Only one subscription is active at a time; calling this again returns
    /// a fresh stream and closes the previous one.
    fn events(&self) -> mpsc::Receiver<HudEvent>;

    /// Hide the overlay so it is excluded from the next capture.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] when the overlay cannot be hidden.
    fn hide_for_capture(&self) -> Result<(), OverlayError>;

    /// Restore the overlay after a capture.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] when the overlay cannot be restored or was
    /// never hidden.
    fn restore_after_capture(&self) -> Result<(), OverlayError>;
}

#[cfg(test)]
mod tests {
    use super::{HudContext, HudScene, OverlayShape, ReviewPrompt};
    use crate::geometry::{NormPoint, Rect};

    fn sample_scene() -> HudScene {
        let point = NormPoint { x: 0.5, y: 0.25 };
        HudScene {
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            shapes: vec![
                OverlayShape::Circle {
                    center: point,
                    radius_px: 24.0,
                },
                OverlayShape::Box {
                    bounds: Rect {
                        x: 10,
                        y: 20,
                        width: 300,
                        height: 200,
                    },
                },
                OverlayShape::Arrow {
                    from: point,
                    to: NormPoint { x: 0.75, y: 0.75 },
                },
                OverlayShape::Label {
                    at: point,
                    text: "Confirm".into(),
                },
            ],
            context: HudContext {
                status_text: "Reviewing".into(),
                review: Some(ReviewPrompt {
                    review_id: 4,
                    summary: "Delete draft.txt".into(),
                    deadline_ms: Some(30_000),
                }),
                review_target: Some(point),
            },
        }
    }

    #[test]
    fn a_scene_with_every_shape_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>>
    {
        let scene = sample_scene();
        let json = serde_json::to_string(&scene)?;
        let back: HudScene = serde_json::from_str(&json)?;
        assert_eq!(back, scene);
        Ok(())
    }

    #[test]
    fn clear_annotations_keeps_the_review_prompt() {
        let mut scene = sample_scene();
        scene.clear_annotations();
        assert_eq!(scene.shapes, Vec::new());
        assert!(scene.context.review.is_some());
        assert_eq!(scene.context.status_text, "Reviewing");
    }
}
