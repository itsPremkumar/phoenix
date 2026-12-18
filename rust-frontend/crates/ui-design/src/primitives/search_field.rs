//! Token-framed search input.

use egui::{Frame, Margin, Response, Role, Stroke, TextEdit, Ui, Vec2, WidgetInfo};

use crate::primitives::{HAIRLINE, body_font, color};
use crate::tokens::TokenSet;

/// Paints a single-line search field bound to `text`.
///
/// `hint` is both the placeholder and the accessible name, so an empty field
/// is still reachable by assistive technology.
#[must_use]
pub fn search_field(ui: &mut Ui, tokens: &TokenSet, text: &mut String, hint: &str) -> Response {
    let frame = Frame::NONE
        .fill(color(tokens.color.surface_raised))
        .stroke(Stroke::new(HAIRLINE, color(tokens.color.border)))
        .corner_radius(tokens.radius.md)
        .inner_margin(Margin::from(Vec2::new(
            tokens.spacing.sm,
            tokens.spacing.xs,
        )));

    let inner = frame.show(ui, |ui| {
        ui.add(
            TextEdit::singleline(text)
                .hint_text(hint)
                .font(body_font(ui, tokens))
                .text_color(color(tokens.color.text_primary))
                .frame(Frame::NONE)
                .desired_width(ui.available_width()),
        )
    });

    let response = inner.inner;
    let hint = hint.to_owned();
    let current = text.clone();
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        let mut info =
            WidgetInfo::text_edit(enabled, current.as_str(), current.as_str(), hint.as_str());
        info.role = Role::SearchInput;
        info.label = Some(hint.clone());
        info
    });
    response
}
