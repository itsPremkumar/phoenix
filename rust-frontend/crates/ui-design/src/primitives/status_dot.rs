//! Token-colored state dot.

use egui::{Response, Role, Sense, Ui, Vec2, WidgetInfo};

use crate::primitives::Status;
use crate::tokens::TokenSet;

/// Paints the state dot for `status` and exposes its name as the accessible label.
#[must_use]
pub fn status_dot(ui: &mut Ui, tokens: &TokenSet, status: Status) -> Response {
    let diameter = tokens.spacing.sm;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());

    if ui.is_rect_visible(rect) {
        ui.painter()
            .circle_filled(rect.center(), diameter / 2.0, status.color(tokens));
    }

    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Status, enabled, status.label()));
    response
}
