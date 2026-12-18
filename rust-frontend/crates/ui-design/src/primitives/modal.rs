//! Modal dialog with token-driven chrome.

use egui::{Color32, Frame, Margin, RichText, Role, Stroke, Ui, Vec2, WidgetInfo};

use crate::primitives::{HAIRLINE, ModalResponse, color, title_font};
use crate::tokens::TokenSet;

/// Opacity of the backdrop scrim derived from the surface color.
const BACKDROP_OPACITY: f32 = 0.8;

/// Shows a modal dialog titled `title` around `content`.
///
/// The dialog is shown for this frame; [`ModalResponse`] reports whether it
/// should stay open and whether the user asked to dismiss it (backdrop click
/// or Escape).
#[must_use]
pub fn modal(
    ui: &mut Ui,
    tokens: &TokenSet,
    title: &str,
    content: impl FnOnce(&mut Ui),
) -> ModalResponse {
    let frame = Frame::NONE
        .fill(color(tokens.color.surface_overlay))
        .stroke(Stroke::new(HAIRLINE, color(tokens.color.border)))
        .corner_radius(tokens.radius.lg)
        .inner_margin(Margin::from(Vec2::new(
            tokens.spacing.lg,
            tokens.spacing.md,
        )));

    let shown = egui::Modal::new(egui::Id::unique(("phoenix-modal", title)))
        .frame(frame)
        .backdrop_color(backdrop(tokens))
        .show(ui.ctx(), |ui| {
            ui.label(
                RichText::new(title)
                    .font(title_font(ui, tokens))
                    .color(color(tokens.color.text_primary)),
            );
            ui.add_space(tokens.spacing.sm);
            content(ui);
        });

    let close_requested = shown.should_close();
    let enabled = ui.is_enabled();
    shown
        .response
        .widget_info(|| WidgetInfo::labeled(Role::Dialog, enabled, title));
    ModalResponse {
        open: !close_requested,
        close_requested,
    }
}

/// Translucent scrim painted behind the dialog.
fn backdrop(tokens: &TokenSet) -> Color32 {
    color(tokens.color.surface).gamma_multiply(BACKDROP_OPACITY)
}
