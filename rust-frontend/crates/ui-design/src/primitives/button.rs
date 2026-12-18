//! Token-painted, accessible button.

use egui::{Color32, CursorIcon, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};

use crate::primitives::{ButtonKind, FOCUS_RING_WIDTH, HAIRLINE, body_font, color};
use crate::tokens::TokenSet;

/// Paints a button labelled `label` and reports its interaction.
///
/// The button only senses clicks while `enabled`; a disabled button still
/// occupies its space and stays in the accessibility tree, marked disabled.
#[must_use]
pub fn button(
    ui: &mut Ui,
    tokens: &TokenSet,
    label: &str,
    kind: ButtonKind,
    enabled: bool,
) -> Response {
    let (fill, ink) = button_colors(tokens, kind, enabled);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), body_font(ui, tokens), ink);
    let padding = Vec2::new(tokens.spacing.md, tokens.spacing.sm);
    let size = galley.size() + padding * 2.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, tokens.radius.md, fill);
        if let Some(stroke) = border(tokens, kind, enabled) {
            painter.rect_stroke(rect, tokens.radius.md, stroke, StrokeKind::Inside);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                tokens.radius.md,
                Stroke::new(FOCUS_RING_WIDTH, color(tokens.color.focus_ring)),
                StrokeKind::Outside,
            );
        }
        painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
    }

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let ui_enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled && ui_enabled, label));
    response
}

/// Fill and text color for a button in its current state.
fn button_colors(tokens: &TokenSet, kind: ButtonKind, enabled: bool) -> (Color32, Color32) {
    if !enabled {
        return (
            color(tokens.color.surface_raised),
            color(tokens.color.text_disabled),
        );
    }
    match kind {
        ButtonKind::Primary => (color(tokens.color.accent), color(tokens.color.accent_text)),
        ButtonKind::Secondary => (
            color(tokens.color.surface_raised),
            color(tokens.color.text_primary),
        ),
        ButtonKind::Ghost => (Color32::TRANSPARENT, color(tokens.color.text_primary)),
        ButtonKind::Danger => (color(tokens.color.danger), color(tokens.color.text_primary)),
    }
}

/// Outline for the button kinds that draw one.
fn border(tokens: &TokenSet, kind: ButtonKind, enabled: bool) -> Option<Stroke> {
    let outlined = !enabled || kind == ButtonKind::Secondary;
    outlined.then(|| Stroke::new(HAIRLINE, color(tokens.color.border)))
}
