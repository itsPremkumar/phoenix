//! Selectable tab strip.

use egui::{CornerRadius, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo, pos2};

use crate::primitives::{TabItem, body_font, color};
use crate::tokens::TokenSet;

/// Thickness of the selected-tab indicator in logical pixels.
const INDICATOR_HEIGHT: f32 = 2.0;

/// Paints `items` as a tab strip and writes the clicked index into `selected`.
///
/// `selected` is left untouched when it is out of range or when no tab was
/// clicked this frame.
#[must_use]
pub fn tabs(ui: &mut Ui, tokens: &TokenSet, items: &[TabItem], selected: &mut usize) -> Response {
    let inner = ui.horizontal(|ui| {
        for (index, item) in items.iter().enumerate() {
            let is_selected = *selected == index;
            ui.push_id(item.id.as_str(), |ui| {
                let ink = if is_selected {
                    color(tokens.color.text_primary)
                } else {
                    color(tokens.color.text_muted)
                };
                let galley =
                    ui.painter()
                        .layout_no_wrap(item.label.clone(), body_font(ui, tokens), ink);
                let padding = Vec2::new(tokens.spacing.md, tokens.spacing.sm);
                let size = galley.size() + padding * 2.0;
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());

                if ui.is_rect_visible(rect) {
                    let painter = ui.painter();
                    painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
                    if is_selected {
                        let indicator = Rect::from_min_max(
                            pos2(rect.left(), rect.bottom() - INDICATOR_HEIGHT),
                            rect.right_bottom(),
                        );
                        painter.rect_filled(
                            indicator,
                            CornerRadius::ZERO,
                            color(tokens.color.accent),
                        );
                    }
                }

                let enabled = ui.is_enabled();
                response.widget_info(|| {
                    WidgetInfo::selected(Role::Tab, enabled, is_selected, item.label.as_str())
                });
                if response.clicked() {
                    *selected = index;
                    ui.ctx().request_repaint();
                }
            });
        }
    });

    let response = inner.response;
    response.widget_info(|| WidgetInfo::new(Role::TabList));
    response
}
