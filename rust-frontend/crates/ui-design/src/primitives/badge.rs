//! Token-painted status badge.

use egui::{Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};

use crate::primitives::{HAIRLINE, Tone, body_font, tone_color};
use crate::tokens::TokenSet;

/// Paints a short `label` in `tone` as an outlined badge.
#[must_use]
pub fn badge(ui: &mut Ui, tokens: &TokenSet, label: &str, tone: Tone) -> Response {
    let ink = tone_color(tokens, tone);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), body_font(ui, tokens), ink);
    let padding = Vec2::new(tokens.spacing.sm, tokens.spacing.xs);
    let size = galley.size() + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_stroke(
            rect,
            tokens.radius.lg,
            Stroke::new(HAIRLINE, ink),
            StrokeKind::Inside,
        );
        painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
    }

    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, enabled, label));
    response
}
