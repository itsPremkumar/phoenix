//! Horizontal action bar.

use egui::{Frame, Margin, Response, Role, Stroke, Ui, Vec2, WidgetInfo};

use crate::primitives::{HAIRLINE, color};
use crate::tokens::TokenSet;

/// Paints a token-framed horizontal toolbar around `content`.
#[must_use]
pub fn toolbar(ui: &mut Ui, tokens: &TokenSet, content: impl FnOnce(&mut Ui)) -> Response {
    let frame = Frame::NONE
        .fill(color(tokens.color.surface_raised))
        .stroke(Stroke::new(HAIRLINE, color(tokens.color.border)))
        .corner_radius(tokens.radius.md)
        .inner_margin(Margin::from(Vec2::new(
            tokens.spacing.sm,
            tokens.spacing.xs,
        )));

    let inner = frame.show(ui, |ui| ui.horizontal(content));
    let response = inner.response;
    response.widget_info(|| WidgetInfo::new(Role::Toolbar));
    response
}
