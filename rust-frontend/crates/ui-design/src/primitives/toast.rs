//! Token-painted transient notification.

use egui::{Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};

use crate::primitives::{HAIRLINE, Toast, body_font, color, tone_color};
use crate::tokens::TokenSet;

/// Paints `notice` as an alert card with a tone-colored border and dot.
#[must_use]
pub fn toast(ui: &mut Ui, tokens: &TokenSet, notice: &Toast) -> Response {
    let ink = color(tokens.color.text_primary);
    let font = body_font(ui, tokens);
    let padding = Vec2::new(tokens.spacing.md, tokens.spacing.sm);
    let dot = tokens.spacing.sm;
    let gap = tokens.spacing.sm;
    let wrap_width = (ui.available_width() - padding.x * 2.0 - dot - gap).max(tokens.spacing.xl);
    let galley = ui
        .painter()
        .layout(notice.message.clone(), font, ink, wrap_width);
    let size = galley.size() + padding * 2.0 + Vec2::new(dot + gap, 0.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let tone = tone_color(tokens, notice.tone);
        painter.rect_filled(rect, tokens.radius.md, color(tokens.color.surface_raised));
        painter.rect_stroke(
            rect,
            tokens.radius.md,
            Stroke::new(HAIRLINE, tone),
            StrokeKind::Inside,
        );
        let dot_center = rect.min + Vec2::new(padding.x + dot / 2.0, rect.height() / 2.0);
        painter.circle_filled(dot_center, dot / 2.0, tone);
        painter.galley(rect.min + padding + Vec2::new(dot + gap, 0.0), galley, ink);
    }

    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Alert, enabled, notice.message.as_str()));
    response
}
