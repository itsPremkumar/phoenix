//! Pure HUD layout: a [`HudScene`] becomes pixel-space [`DrawCommand`]s.
//!
//! The HUD surface is a window covering exactly the scene bounds, so every
//! command coordinate is local to that surface: `(0, 0)` is the top-left corner
//! of the scene bounds and `y` grows downward. Normalized points are mapped
//! with [`CoordinateMapper::to_pixels`] and then translated by the bounds
//! origin, which keeps negative-origin monitors correct. Point-like commands
//! address the center of the mapped pixel, matching the pixel-center
//! convention of [`CoordinateMapper::to_norm`]; rectangle commands use pixel
//! edges.
//!
//! Annotation boxes are already in virtual-desktop pixels and are translated
//! into surface space unchanged: a box may extend past the surface, and the
//! backend clips it while painting.
//!
//! Text is measured with the deterministic placeholder model in [`crate::text`];
//! a real font backend replaces that model without changing this layout.
//! Commands are emitted in paint order: annotations first, then the status
//! chip, the review target marker and the review card with its Confirm and
//! Cancel buttons.

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::{CoordinateMapper, NormPoint, Rect};
use phoenix_desktop_types::hud::{HudContext, HudScene, OverlayShape, ReviewPrompt};

use crate::input::{ReviewButton, ReviewButtons};
use crate::text;

/// Margin between HUD chrome and the surface edge, in pixels.
const EDGE_MARGIN_PX: u32 = 8;

/// Inner horizontal padding of a text chip, in pixels.
const CHIP_PADDING_PX: u32 = 8;

/// Height of the status chip, in pixels.
const STATUS_HEIGHT_PX: u32 = 26;

/// Font size of the status line, in pixels.
const STATUS_FONT_PX: u32 = 14;

/// Vertical inset of a text line from the top of its chip, in pixels.
const TEXT_INSET_Y_PX: u32 = 6;

/// Height of an annotation label chip, in pixels.
const LABEL_HEIGHT_PX: u32 = 24;

/// Font size of annotation labels, in pixels.
const LABEL_FONT_PX: u32 = 13;

/// Height of the review card, in pixels.
const REVIEW_HEIGHT_PX: u32 = 112;

/// Font size of review card text, in pixels.
const REVIEW_FONT_PX: u32 = 14;

/// Font size of review button labels, in pixels.
const BUTTON_FONT_PX: u32 = 13;

/// Distance between review card text lines, in pixels.
const REVIEW_LINE_STEP_PX: u32 = 22;

/// Stroke width of chip borders, in pixels.
const BORDER_PX: u32 = 1;

/// Stroke width of annotation outlines, in pixels.
const ANNOTATION_STROKE_PX: u32 = 2;

/// Radius of the marker drawn on the review target, in pixels.
const REVIEW_TARGET_RADIUS_PX: f64 = 20.0;

/// Radius of the dot drawn for a zero-length arrow, in pixels.
const DEGENERATE_ARROW_RADIUS_PX: f64 = 2.0;

/// Arrow shafts shorter than this draw a dot instead, in pixels.
const MIN_ARROW_LENGTH_PX: f64 = 1.0;

/// Maximum arrow head length, in pixels.
const ARROW_HEAD_PX: f64 = 14.0;

/// Arrow head length as a fraction of the shaft, before the maximum.
const ARROW_HEAD_RATIO: f64 = 0.42;

/// Spread of the two arrow head wings, as a fraction of the direction.
const ARROW_HEAD_SPREAD: f64 = 0.55;

/// Offset from a pixel corner to its center.
const PIXEL_CENTER_OFFSET: f64 = 0.5;

/// Title of the review card.
const REVIEW_TITLE: &str = "Review required";

/// Prefix of the review deadline line.
const REVIEW_DEADLINE_PREFIX: &str = "Auto-cancel in ";

/// An 8-bit RGBA color.
///
/// The platform backend maps it to its own color type; layout never depends on
/// a color space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel; `255` is opaque.
    pub a: u8,
}

impl Rgba {
    /// Build a color from its four channels.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Primary text color.
    pub const INK: Self = Self::new(244, 241, 234, 255);

    /// Secondary text color.
    pub const MUTED: Self = Self::new(156, 160, 168, 255);

    /// Accent used for the review target and the deadline.
    pub const ACCENT: Self = Self::new(217, 78, 40, 255);

    /// Panel background.
    pub const PANEL: Self = Self::new(20, 21, 24, 248);

    /// Panel border.
    pub const PANEL_RIM: Self = Self::new(47, 50, 56, 220);

    /// Annotation outline color.
    pub const GLASS_LINE: Self = Self::new(240, 249, 255, 255);
}

/// A point in surface pixels.
///
/// The origin is the top-left corner of the scene bounds and `y` grows
/// downward. Point-like commands address the center of the pixel they were
/// mapped from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Horizontal coordinate in pixels.
    pub x: f64,
    /// Vertical coordinate in pixels.
    pub y: f64,
}

/// One primitive the platform backend paints, in surface pixels.
///
/// Coordinates are `f64` so layout math stays exact and the backend converts
/// to its own raster types once.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    /// Fill a rectangle.
    FillRect {
        /// Rectangle in surface pixels.
        rect: Rect,
        /// Fill color.
        color: Rgba,
    },
    /// Stroke a rectangle outline.
    StrokeRect {
        /// Rectangle in surface pixels.
        rect: Rect,
        /// Stroke color.
        color: Rgba,
        /// Stroke width in pixels.
        width_px: u32,
    },
    /// Draw a straight line between two points.
    Line {
        /// Start of the line.
        from: Point,
        /// End of the line.
        to: Point,
        /// Stroke color.
        color: Rgba,
        /// Stroke width in pixels.
        width_px: u32,
    },
    /// Draw a circle outline.
    CircleOutline {
        /// Center in surface pixels.
        center: Point,
        /// Radius in pixels.
        radius_px: f64,
        /// Stroke color.
        color: Rgba,
        /// Stroke width in pixels.
        width_px: u32,
    },
    /// Draw one line of text.
    TextRun {
        /// Top-left origin of the text box in surface pixels.
        origin: Point,
        /// Text already shortened to what the chip can show.
        text: String,
        /// Text color.
        color: Rgba,
        /// Font size in pixels.
        size_px: u32,
    },
}

/// Presentation inputs that do not belong to the scene itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayoutOptions {
    /// Milliseconds elapsed since the current review prompt was presented.
    ///
    /// The deadline line counts down the review deadline minus this value.
    pub elapsed_ms: u64,
}

/// Lay out a whole scene: annotations, then status and review chrome.
///
/// # Errors
///
/// Returns [`OverlayError::Platform`] when the scene bounds are empty but the
/// scene carries annotation shapes, when a normalized point lies outside
/// `0..=1`, when a shape carries invalid geometry, or when a coordinate does
/// not fit the surface pixel space. An empty scene on an empty surface is not
/// an error: it lays out to no commands.
pub fn layout_scene(
    scene: &HudScene,
    options: LayoutOptions,
) -> Result<Vec<DrawCommand>, OverlayError> {
    let mut commands = layout_annotations(&scene.shapes, scene.bounds)?;
    commands.extend(layout_context(&scene.context, scene.bounds, options)?);
    Ok(commands)
}

/// Lay out annotation shapes in surface pixels.
///
/// Shapes are only refused for bad geometry; a shape that falls outside the
/// surface is kept and left for the backend to clip.
///
/// # Errors
///
/// Returns [`OverlayError::Platform`] when `shapes` is not empty and the
/// bounds have no area, when a normalized point lies outside `0..=1`, when a
/// circle radius is not positive and finite, or when a coordinate does not fit
/// the surface pixel space.
pub fn layout_annotations(
    shapes: &[OverlayShape],
    bounds: Rect,
) -> Result<Vec<DrawCommand>, OverlayError> {
    if shapes.is_empty() {
        return Ok(Vec::new());
    }
    if !bounds.is_valid() {
        return Err(OverlayError::Platform(
            "scene bounds are empty but annotations are present".into(),
        ));
    }
    let mut commands = Vec::with_capacity(shapes.len());
    for shape in shapes {
        match shape {
            OverlayShape::Circle { center, radius_px } => {
                if !radius_px.is_finite() || *radius_px <= 0.0 {
                    return Err(OverlayError::Platform(format!(
                        "circle radius {radius_px} is not a positive finite number"
                    )));
                }
                commands.push(DrawCommand::CircleOutline {
                    center: local_point(*center, bounds)?,
                    radius_px: *radius_px,
                    color: Rgba::GLASS_LINE,
                    width_px: ANNOTATION_STROKE_PX,
                });
            }
            OverlayShape::Box { bounds: box_bounds } => {
                commands.push(DrawCommand::StrokeRect {
                    rect: local_rect(*box_bounds, bounds)?,
                    color: Rgba::GLASS_LINE,
                    width_px: ANNOTATION_STROKE_PX,
                });
            }
            OverlayShape::Arrow { from, to } => {
                let from = local_point(*from, bounds)?;
                let to = local_point(*to, bounds)?;
                commands.extend(arrow_commands(from, to));
            }
            OverlayShape::Label { at, text: label } => {
                commands.extend(label_commands(*at, label, bounds)?);
            }
        }
    }
    Ok(commands)
}

/// Lay out the status chip, the review target marker and the review card.
///
/// A surface without area suppresses all context chrome and yields no
/// commands: there is nothing to show, so it is not an error.
///
/// # Errors
///
/// Returns [`OverlayError::Platform`] when a review target lies outside
/// `0..=1` normalized space or cannot be represented in surface pixels.
pub fn layout_context(
    context: &HudContext,
    bounds: Rect,
    options: LayoutOptions,
) -> Result<Vec<DrawCommand>, OverlayError> {
    let mut commands = Vec::new();
    if !bounds.is_valid() {
        return Ok(commands);
    }
    if !context.status_text.is_empty() {
        commands.extend(status_commands(&context.status_text, bounds));
    }
    if let Some(target) = context.review_target {
        commands.push(DrawCommand::CircleOutline {
            center: local_point(target, bounds)?,
            radius_px: REVIEW_TARGET_RADIUS_PX,
            color: Rgba::ACCENT,
            width_px: ANNOTATION_STROKE_PX,
        });
    }
    if let Some(prompt) = &context.review {
        commands.extend(review_commands(prompt, bounds, options.elapsed_ms));
    }
    Ok(commands)
}

/// Lay out the status chip docked at the top-left corner.
fn status_commands(text: &str, bounds: Rect) -> Vec<DrawCommand> {
    let margin = coordinate(EDGE_MARGIN_PX);
    let chip_width = text::width_px(text)
        .saturating_add(CHIP_PADDING_PX.saturating_mul(2))
        .min(bounds.width.saturating_sub(EDGE_MARGIN_PX));
    let chip_height = STATUS_HEIGHT_PX.min(bounds.height.saturating_sub(EDGE_MARGIN_PX));
    if chip_width == 0 || chip_height == 0 {
        return Vec::new();
    }
    let rect = Rect {
        x: margin,
        y: margin,
        width: chip_width,
        height: chip_height,
    };
    let fitted = text::fit(text, inner_width(chip_width));
    let mut commands = vec![
        DrawCommand::FillRect {
            rect,
            color: Rgba::PANEL,
        },
        DrawCommand::StrokeRect {
            rect,
            color: Rgba::PANEL_RIM,
            width_px: BORDER_PX,
        },
    ];
    if !fitted.is_empty() {
        commands.push(DrawCommand::TextRun {
            origin: chip_text_origin(rect),
            text: fitted,
            color: Rgba::INK,
            size_px: STATUS_FONT_PX,
        });
    }
    commands
}

/// The review card docked to the bottom edge of a surface, if it has area.
///
/// The card is also the input region of the review: [`ReviewButtons`] lays the
/// Confirm and Cancel buttons out inside it, and the surface hit-tests exactly
/// these rectangles. Width and height are clamped to the surface, so a very
/// small surface still yields the part of the card that fits.
#[must_use]
pub fn review_card(bounds: Rect) -> Option<Rect> {
    if !bounds.is_valid() {
        return None;
    }
    let card_width = bounds
        .width
        .saturating_sub(EDGE_MARGIN_PX.saturating_mul(2));
    let card_height = REVIEW_HEIGHT_PX.min(bounds.height.saturating_sub(EDGE_MARGIN_PX));
    if card_width == 0 || card_height == 0 {
        return None;
    }
    Some(Rect {
        x: coordinate(EDGE_MARGIN_PX),
        y: bottom_origin(bounds.height, card_height, EDGE_MARGIN_PX),
        width: card_width,
        height: card_height,
    })
}

/// Lay out the review card: title, summary, deadline and the two buttons.
fn review_commands(prompt: &ReviewPrompt, bounds: Rect, elapsed_ms: u64) -> Vec<DrawCommand> {
    let Some(rect) = review_card(bounds) else {
        return Vec::new();
    };
    let available = inner_width(rect.width);
    let first = chip_text_origin(rect);
    let step = f64::from(REVIEW_LINE_STEP_PX);
    let mut commands = vec![
        DrawCommand::FillRect {
            rect,
            color: Rgba::PANEL,
        },
        DrawCommand::StrokeRect {
            rect,
            color: Rgba::PANEL_RIM,
            width_px: BORDER_PX,
        },
    ];
    let title = text::fit(REVIEW_TITLE, available);
    if !title.is_empty() {
        commands.push(DrawCommand::TextRun {
            origin: first,
            text: title,
            color: Rgba::INK,
            size_px: REVIEW_FONT_PX,
        });
    }
    let summary = text::fit(&prompt.summary, available);
    if !summary.is_empty() {
        commands.push(DrawCommand::TextRun {
            origin: Point {
                x: first.x,
                y: first.y + step,
            },
            text: summary,
            color: Rgba::MUTED,
            size_px: REVIEW_FONT_PX,
        });
    }
    if let Some(deadline_ms) = prompt.deadline_ms {
        let deadline = text::fit(
            &deadline_text(deadline_ms.saturating_sub(elapsed_ms)),
            available,
        );
        if !deadline.is_empty() {
            commands.push(DrawCommand::TextRun {
                origin: Point {
                    x: first.x,
                    y: first.y + step + step,
                },
                text: deadline,
                color: Rgba::ACCENT,
                size_px: REVIEW_FONT_PX,
            });
        }
    }
    let buttons = ReviewButtons::layout(rect);
    // Cancel is painted first so an overlapping Confirm stays on top, matching
    // the hit-test order.
    for button in [ReviewButton::Cancel, ReviewButton::Confirm] {
        commands.extend(button_commands(&buttons, button));
    }
    commands
}

/// Build the chip and label of one review button.
fn button_commands(buttons: &ReviewButtons, button: ReviewButton) -> Vec<DrawCommand> {
    let rect = buttons.rect(button);
    let (rim, ink) = match button {
        ReviewButton::Confirm => (Rgba::ACCENT, Rgba::INK),
        ReviewButton::Cancel => (Rgba::PANEL_RIM, Rgba::MUTED),
    };
    let mut commands = vec![
        DrawCommand::FillRect {
            rect,
            color: Rgba::PANEL,
        },
        DrawCommand::StrokeRect {
            rect,
            color: rim,
            width_px: BORDER_PX,
        },
    ];
    let fitted = text::fit(button.label(), inner_width(rect.width));
    if !fitted.is_empty() {
        commands.push(DrawCommand::TextRun {
            origin: chip_text_origin(rect),
            text: fitted,
            color: ink,
            size_px: BUTTON_FONT_PX,
        });
    }
    commands
}

/// Format the remaining review time, rounding up to whole seconds.
fn deadline_text(remaining_ms: u64) -> String {
    let remaining = std::time::Duration::from_millis(remaining_ms);
    let seconds = remaining
        .as_secs()
        .saturating_add(u64::from(remaining.subsec_millis() > 0));
    format!("{REVIEW_DEADLINE_PREFIX}{seconds}s")
}

/// Build the label chip and its text run.
fn label_commands(
    at: NormPoint,
    label: &str,
    bounds: Rect,
) -> Result<Vec<DrawCommand>, OverlayError> {
    let (anchor_x, anchor_y) = local_pixel(at, bounds)?;
    let chip_width = text::width_px(label)
        .saturating_add(CHIP_PADDING_PX.saturating_mul(2))
        .min(bounds.width);
    let chip_height = LABEL_HEIGHT_PX.min(bounds.height);
    if chip_width == 0 || chip_height == 0 {
        return Ok(Vec::new());
    }
    let rect = Rect {
        x: clamp_origin(anchor_x, bounds.width, chip_width),
        y: clamp_origin(anchor_y, bounds.height, chip_height),
        width: chip_width,
        height: chip_height,
    };
    let mut commands = vec![
        DrawCommand::FillRect {
            rect,
            color: Rgba::PANEL,
        },
        DrawCommand::StrokeRect {
            rect,
            color: Rgba::PANEL_RIM,
            width_px: BORDER_PX,
        },
    ];
    let fitted = text::fit(label, inner_width(chip_width));
    if !fitted.is_empty() {
        commands.push(DrawCommand::TextRun {
            origin: chip_text_origin(rect),
            text: fitted,
            color: Rgba::INK,
            size_px: LABEL_FONT_PX,
        });
    }
    Ok(commands)
}

/// Draw an arrow shaft with two head wings, or a dot when it has no length.
fn arrow_commands(from: Point, to: Point) -> Vec<DrawCommand> {
    let delta_x = to.x - from.x;
    let delta_y = to.y - from.y;
    let length = delta_x.hypot(delta_y);
    if length < MIN_ARROW_LENGTH_PX {
        return vec![DrawCommand::CircleOutline {
            center: from,
            radius_px: DEGENERATE_ARROW_RADIUS_PX,
            color: Rgba::GLASS_LINE,
            width_px: ANNOTATION_STROKE_PX,
        }];
    }
    let unit_x = delta_x / length;
    let unit_y = delta_y / length;
    let head = (ARROW_HEAD_RATIO * length).min(ARROW_HEAD_PX);
    let mut commands = vec![DrawCommand::Line {
        from,
        to,
        color: Rgba::GLASS_LINE,
        width_px: ANNOTATION_STROKE_PX,
    }];
    for side in [-ARROW_HEAD_SPREAD, ARROW_HEAD_SPREAD] {
        commands.push(DrawCommand::Line {
            from: to,
            to: Point {
                x: to.x - head * side.mul_add(unit_y, unit_x),
                y: to.y - head * (-side).mul_add(unit_x, unit_y),
            },
            color: Rgba::GLASS_LINE,
            width_px: ANNOTATION_STROKE_PX,
        });
    }
    commands
}

/// Map a normalized point to the local pixel that contains it.
fn local_pixel(point: NormPoint, bounds: Rect) -> Result<(i32, i32), OverlayError> {
    let (x, y) = CoordinateMapper::to_pixels(point, bounds)
        .map_err(|error| OverlayError::Platform(error.to_string()))?;
    Ok((local_offset(bounds.x, x)?, local_offset(bounds.y, y)?))
}

/// Map a normalized point to the local center of its pixel.
fn local_point(point: NormPoint, bounds: Rect) -> Result<Point, OverlayError> {
    let (x, y) = local_pixel(point, bounds)?;
    Ok(Point {
        x: f64::from(x) + PIXEL_CENTER_OFFSET,
        y: f64::from(y) + PIXEL_CENTER_OFFSET,
    })
}

/// Translate an absolute desktop rectangle into surface space.
fn local_rect(rect: Rect, surface: Rect) -> Result<Rect, OverlayError> {
    Ok(Rect {
        x: local_offset(surface.x, rect.x)?,
        y: local_offset(surface.y, rect.y)?,
        width: rect.width,
        height: rect.height,
    })
}

/// Translate one absolute desktop coordinate into surface space.
fn local_offset(origin: i32, absolute: i32) -> Result<i32, OverlayError> {
    i32::try_from(i64::from(absolute) - i64::from(origin)).map_err(|_| {
        OverlayError::Platform(format!(
            "coordinate {absolute} is too far from surface origin {origin}"
        ))
    })
}

/// Clamp a chip origin so the chip stays fully inside the surface.
fn clamp_origin(origin: i32, extent: u32, length: u32) -> i32 {
    let max = i32::try_from(extent.saturating_sub(length)).unwrap_or(i32::MAX);
    origin.clamp(0, max)
}

/// Top of a panel `length` pixels tall docked to the bottom edge.
fn bottom_origin(extent: u32, length: u32, margin: u32) -> i32 {
    i32::try_from(extent.saturating_sub(length).saturating_sub(margin)).unwrap_or(i32::MAX)
}

/// Width available to text inside a chip of `chip_width` pixels.
fn inner_width(chip_width: u32) -> u32 {
    chip_width.saturating_sub(CHIP_PADDING_PX.saturating_mul(2))
}

/// Top-left origin of the first text line inside a chip.
fn chip_text_origin(chip: Rect) -> Point {
    Point {
        x: f64::from(chip.x) + f64::from(CHIP_PADDING_PX),
        y: f64::from(chip.y) + f64::from(TEXT_INSET_Y_PX),
    }
}

/// Convert a layout constant into a surface coordinate.
///
/// Layout constants are tiny compared to `i32::MAX`; the fallback only keeps
/// absurd values from panicking.
fn coordinate(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::error::OverlayError;
    use phoenix_desktop_types::geometry::{NormPoint, Rect};
    use phoenix_desktop_types::hud::{HudContext, HudScene, OverlayShape, ReviewPrompt};

    use super::{
        layout_annotations, layout_context, layout_scene, review_card, DrawCommand, LayoutOptions,
        Rgba,
    };
    use crate::input::{ReviewButton, ReviewButtons};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SURFACE: Rect = Rect {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    };

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn texts(commands: &[DrawCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                DrawCommand::TextRun { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn circle_count(commands: &[DrawCommand]) -> usize {
        commands
            .iter()
            .filter(|command| matches!(command, DrawCommand::CircleOutline { .. }))
            .count()
    }

    fn empty_scene(bounds: Rect) -> HudScene {
        HudScene {
            bounds,
            shapes: Vec::new(),
            context: HudContext::default(),
        }
    }

    #[test]
    fn a_circle_maps_through_the_pixel_mapper() -> TestResult {
        let mut scene = empty_scene(SURFACE);
        scene.shapes.push(OverlayShape::Circle {
            center: NormPoint { x: 0.5, y: 0.5 },
            radius_px: 12.0,
        });
        let commands = layout_scene(&scene, LayoutOptions::default())?;
        let command = commands.first().ok_or("missing circle command")?;
        match command {
            DrawCommand::CircleOutline {
                center,
                radius_px,
                color,
                width_px,
            } => {
                assert_close(center.x, 100.5);
                assert_close(center.y, 50.5);
                assert_close(*radius_px, 12.0);
                assert_eq!(*color, Rgba::GLASS_LINE);
                assert_eq!(*width_px, 2);
            }
            other => return Err(format!("expected a circle outline, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn a_box_on_a_negative_origin_monitor_is_translated_into_surface_space() -> TestResult {
        let bounds = Rect {
            x: -1920,
            y: -200,
            width: 1920,
            height: 1080,
        };
        let shape = OverlayShape::Box {
            bounds: Rect {
                x: -1900,
                y: -150,
                width: 100,
                height: 50,
            },
        };
        let commands = layout_annotations(&[shape], bounds)?;
        assert_eq!(
            commands,
            vec![DrawCommand::StrokeRect {
                rect: Rect {
                    x: 20,
                    y: 50,
                    width: 100,
                    height: 50,
                },
                color: Rgba::GLASS_LINE,
                width_px: 2,
            }]
        );
        Ok(())
    }

    #[test]
    fn an_arrow_has_a_shaft_and_two_head_wings() -> TestResult {
        let shape = OverlayShape::Arrow {
            from: NormPoint { x: 0.25, y: 0.5 },
            to: NormPoint { x: 0.75, y: 0.5 },
        };
        let commands = layout_annotations(&[shape], SURFACE)?;
        assert_eq!(commands.len(), 3);
        let shaft = commands.first().ok_or("missing arrow shaft")?;
        match shaft {
            DrawCommand::Line { from, to, .. } => {
                assert_close(from.x, 50.5);
                assert_close(from.y, 50.5);
                assert_close(to.x, 150.5);
                assert_close(to.y, 50.5);
            }
            other => return Err(format!("expected the shaft line, got {other:?}").into()),
        }
        let mut wings = commands.iter().skip(1);
        let first = wings.next().ok_or("missing first wing")?;
        let second = wings.next().ok_or("missing second wing")?;
        let wing_y = |command: &DrawCommand| -> Option<f64> {
            match command {
                DrawCommand::Line { to, .. } => Some(to.y),
                _ => None,
            }
        };
        let first_y = wing_y(first).ok_or("first wing is not a line")?;
        let second_y = wing_y(second).ok_or("second wing is not a line")?;
        // The wings sit on opposite sides of the horizontal shaft.
        assert!(first_y < 50.5 && second_y > 50.5);
        Ok(())
    }

    #[test]
    fn a_zero_length_arrow_becomes_a_dot() -> TestResult {
        let shape = OverlayShape::Arrow {
            from: NormPoint { x: 0.5, y: 0.5 },
            to: NormPoint { x: 0.5, y: 0.5 },
        };
        let commands = layout_annotations(&[shape], SURFACE)?;
        assert_eq!(circle_count(&commands), 1);
        Ok(())
    }

    #[test]
    fn a_label_chip_is_clamped_inside_the_surface() -> TestResult {
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 40,
        };
        let shape = OverlayShape::Label {
            at: NormPoint { x: 1.0, y: 1.0 },
            text: "Confirm".into(),
        };
        let commands = layout_annotations(&[shape], bounds)?;
        let command = commands.first().ok_or("missing label chip")?;
        match command {
            DrawCommand::FillRect { rect, .. } => {
                assert_eq!(
                    *rect,
                    Rect {
                        x: 28,
                        y: 16,
                        width: 72,
                        height: 24,
                    }
                );
            }
            other => return Err(format!("expected the chip fill, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn an_empty_scene_lays_out_to_nothing() -> TestResult {
        let scene = empty_scene(Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        });
        assert_eq!(layout_scene(&scene, LayoutOptions::default())?, Vec::new());
        Ok(())
    }

    #[test]
    fn shapes_on_an_empty_surface_are_a_typed_error() {
        let shape = OverlayShape::Circle {
            center: NormPoint { x: 0.5, y: 0.5 },
            radius_px: 4.0,
        };
        let result = layout_annotations(
            &[shape],
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
        );
        assert!(matches!(result, Err(OverlayError::Platform(_))));
    }

    #[test]
    fn odd_sized_bounds_map_to_their_last_pixel() -> TestResult {
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 37,
            height: 11,
        };
        let shape = OverlayShape::Circle {
            center: NormPoint { x: 1.0, y: 1.0 },
            radius_px: 3.0,
        };
        let commands = layout_annotations(&[shape], bounds)?;
        let command = commands.first().ok_or("missing circle")?;
        match command {
            DrawCommand::CircleOutline { center, .. } => {
                assert_close(center.x, 36.5);
                assert_close(center.y, 10.5);
            }
            other => return Err(format!("expected a circle outline, got {other:?}").into()),
        }
        Ok(())
    }

    #[test]
    fn clearing_annotations_keeps_the_review_prompt() -> TestResult {
        let mut scene = HudScene {
            bounds: SURFACE,
            shapes: vec![OverlayShape::Circle {
                center: NormPoint { x: 0.5, y: 0.5 },
                radius_px: 8.0,
            }],
            context: HudContext {
                status_text: "Reviewing".into(),
                review: Some(ReviewPrompt {
                    review_id: 4,
                    summary: "Delete draft.txt".into(),
                    deadline_ms: Some(30_000),
                }),
                review_target: None,
            },
        };
        scene.clear_annotations();
        let commands = layout_scene(&scene, LayoutOptions::default())?;
        assert_eq!(circle_count(&commands), 0);
        let lines = texts(&commands);
        assert!(lines.iter().any(|line| line == "Review required"));
        assert!(lines.iter().any(|line| line == "Delete draft.txt"));
        assert!(lines.iter().any(|line| line == "Reviewing"));
        Ok(())
    }

    #[test]
    fn the_review_deadline_counts_down_to_whole_seconds() -> TestResult {
        let context = HudContext {
            status_text: String::new(),
            review: Some(ReviewPrompt {
                review_id: 7,
                summary: "Delete draft.txt".into(),
                deadline_ms: Some(30_000),
            }),
            review_target: None,
        };
        let at_start = texts(&layout_context(
            &context,
            SURFACE,
            LayoutOptions { elapsed_ms: 0 },
        )?);
        assert!(at_start.iter().any(|line| line == "Auto-cancel in 30s"));
        // 500 ms left rounds up to one second.
        let almost = texts(&layout_context(
            &context,
            SURFACE,
            LayoutOptions { elapsed_ms: 29_500 },
        )?);
        assert!(almost.iter().any(|line| line == "Auto-cancel in 1s"));
        let expired = texts(&layout_context(
            &context,
            SURFACE,
            LayoutOptions { elapsed_ms: 31_000 },
        )?);
        assert!(expired.iter().any(|line| line == "Auto-cancel in 0s"));
        Ok(())
    }

    #[test]
    fn a_summary_is_truncated_without_splitting_multibyte_characters() -> TestResult {
        let narrow = Rect {
            x: 0,
            y: 0,
            width: 60,
            height: 100,
        };
        let context = HudContext {
            status_text: String::new(),
            review: Some(ReviewPrompt {
                review_id: 1,
                summary: "日本語テキスト".into(),
                deadline_ms: None,
            }),
            review_target: None,
        };
        let lines = texts(&layout_context(&context, narrow, LayoutOptions::default())?);
        // The card is 44 px wide, leaving 28 px of text: two cells plus the ellipsis.
        assert!(lines.iter().any(|line| line == "日本…"));
        Ok(())
    }

    #[test]
    fn status_text_is_truncated_to_a_narrow_surface() -> TestResult {
        let narrow = Rect {
            x: 0,
            y: 0,
            width: 60,
            height: 100,
        };
        let context = HudContext {
            status_text: "Reviewing".into(),
            review: None,
            review_target: None,
        };
        let lines = texts(&layout_context(&context, narrow, LayoutOptions::default())?);
        assert_eq!(lines, vec!["Rev…".to_string()]);
        Ok(())
    }

    #[test]
    fn a_review_target_is_marked_only_when_present() -> TestResult {
        let target = HudContext {
            status_text: String::new(),
            review: None,
            review_target: Some(NormPoint { x: 0.5, y: 0.5 }),
        };
        let commands = layout_context(&target, SURFACE, LayoutOptions::default())?;
        let command = commands.first().ok_or("missing target marker")?;
        match command {
            DrawCommand::CircleOutline { center, .. } => {
                assert_close(center.x, 100.5);
                assert_close(center.y, 50.5);
            }
            other => return Err(format!("expected a circle outline, got {other:?}").into()),
        }
        let without = HudContext::default();
        assert_eq!(
            layout_context(&without, SURFACE, LayoutOptions::default())?,
            Vec::new()
        );
        Ok(())
    }

    #[test]
    fn an_out_of_range_point_is_refused_not_clamped() {
        let shape = OverlayShape::Circle {
            center: NormPoint { x: 1.5, y: 0.5 },
            radius_px: 4.0,
        };
        assert!(layout_annotations(&[shape], SURFACE).is_err());
    }

    #[test]
    fn zero_width_surface_suppresses_context_chrome() -> TestResult {
        let context = HudContext {
            status_text: "Reviewing".into(),
            review: Some(ReviewPrompt {
                review_id: 1,
                summary: "Delete draft.txt".into(),
                deadline_ms: Some(1_000),
            }),
            review_target: Some(NormPoint { x: 0.5, y: 0.5 }),
        };
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 100,
        };
        assert_eq!(
            layout_context(&context, bounds, LayoutOptions::default())?,
            Vec::new()
        );
        Ok(())
    }

    #[test]
    fn a_long_label_is_truncated_to_its_chip() -> TestResult {
        let shape = OverlayShape::Label {
            at: NormPoint { x: 0.0, y: 0.0 },
            text: "abcdefghijklmnopqrstuvwxyz0123456789".into(),
        };
        let commands = layout_annotations(&[shape], SURFACE)?;
        let run = commands
            .iter()
            .find_map(|command| match command {
                DrawCommand::TextRun { text, .. } => Some(text.clone()),
                _ => None,
            })
            .ok_or("missing label text")?;
        // The chip spans the surface, leaving 184 px: 22 cells plus the ellipsis.
        assert_eq!(run.chars().count(), 23);
        assert!(run.ends_with('…'));
        Ok(())
    }

    #[test]
    fn the_review_card_docks_to_the_bottom_edge() -> TestResult {
        let card = review_card(SURFACE).ok_or("the surface has no review card")?;
        assert_eq!(card.x, 8);
        assert_eq!(card.width, SURFACE.width - 16);
        assert_eq!(card.y + i32::try_from(card.height)?, 100 - 8);
        // No card on a surface with no area.
        assert_eq!(
            review_card(Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 100,
            }),
            None
        );
        Ok(())
    }

    #[test]
    fn the_review_buttons_are_painted_where_they_are_hit_tested() -> TestResult {
        let context = HudContext {
            status_text: String::new(),
            review: Some(ReviewPrompt {
                review_id: 5,
                summary: "Send the draft".into(),
                deadline_ms: None,
            }),
            review_target: None,
        };
        let commands = layout_context(&context, SURFACE, LayoutOptions::default())?;
        let card = review_card(SURFACE).ok_or("the surface has no review card")?;
        let buttons = ReviewButtons::layout(card);
        for button in [ReviewButton::Confirm, ReviewButton::Cancel] {
            let rect = buttons.rect(button);
            let origin = commands
                .iter()
                .find_map(|command| match command {
                    DrawCommand::TextRun { origin, text, .. } if text == button.label() => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .ok_or_else(|| format!("missing {} label", button.label()))?;
            assert!(origin.x >= f64::from(rect.x));
            assert!(origin.y >= f64::from(rect.y));
            assert!(origin.x < f64::from(rect.x) + f64::from(rect.width));
            assert!(origin.y < f64::from(rect.y) + f64::from(rect.height));
        }
        // Without a review there are no buttons to click.
        let idle = HudContext::default();
        let idle_commands = layout_context(&idle, SURFACE, LayoutOptions::default())?;
        assert!(!idle_commands.iter().any(|command| matches!(
            command,
            DrawCommand::TextRun { text, .. }
                if text == ReviewButton::Confirm.label() || text == ReviewButton::Cancel.label()
        )));
        Ok(())
    }
}
