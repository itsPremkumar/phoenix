//! The application shell: navigation rail plus the active section body.

use egui::{CentralPanel, Panel, Role, ScrollArea, Ui, WidgetInfo};
use ui_core::config::LimitsConfig;
use ui_core::copy::CopyCatalog;
use ui_core::section::{SectionId, SectionRegistry};
use ui_core::state::{AppState, ScreenContext};
use ui_design::tokens::TokenSet;

/// Id salt of the left navigation rail.
const RAIL_ID: &str = "phoenix-navigation-rail";

/// Draws the navigation rail and the body of the active section.
///
/// `navigation` is the ordered section list from `UiConfig::navigation`, so the
/// rail always matches the configuration, and `registry` resolves the renderer
/// for the active id.
pub fn app_shell(
    ctx: &mut ScreenContext<'_>,
    navigation: &[SectionId],
    registry: &SectionRegistry,
) {
    let ScreenContext {
        ui,
        tokens,
        copy,
        state,
        limits,
    } = ctx;
    Panel::left(RAIL_ID).resizable(false).show(ui, |ui| {
        draw_rail(ui, tokens, copy, state, navigation);
    });
    CentralPanel::default().show(ui, |ui| {
        ScrollArea::vertical().show(ui, |ui| {
            draw_body(ui, tokens, copy, state, limits, registry);
        });
    });
}

/// Draws one selectable tab per configured navigation entry.
fn draw_rail(
    ui: &mut Ui,
    tokens: &TokenSet,
    copy: &CopyCatalog,
    state: &mut AppState,
    navigation: &[SectionId],
) {
    ui.add_space(tokens.spacing.sm);
    ui.style_mut().spacing.item_spacing.y = tokens.spacing.xs;
    for id in navigation {
        let key = format!("nav.{id}");
        let label = match copy.get(&key) {
            Ok(label) => label,
            Err(error) => {
                ui.label(error.to_string());
                continue;
            }
        };
        let selected = state.active_section == *id;
        let enabled = ui.is_enabled();
        let response = ui.selectable_label(selected, label);
        response.widget_info(|| WidgetInfo::selected(Role::Tab, enabled, selected, label));
        if response.clicked() {
            state.active_section = id.clone();
        }
    }
}

/// Draws the renderer registered for the active section.
fn draw_body(
    ui: &mut Ui,
    tokens: &TokenSet,
    copy: &CopyCatalog,
    state: &mut AppState,
    limits: &LimitsConfig,
    registry: &SectionRegistry,
) {
    let mut body = ScreenContext {
        ui,
        tokens,
        copy,
        state,
        limits,
    };
    match registry.resolve(&body.state.active_section) {
        Some(renderer) => renderer(&mut body),
        None => match body.copy.get("section.missing") {
            Ok(text) => {
                body.ui.label(text);
            }
            Err(error) => {
                body.ui.label(error.to_string());
            }
        },
    }
}

/// Placeholder body shared by every shipped section.
///
/// The shell only calls the renderer registered for the active id, so the
/// active id names this section.
pub(crate) fn placeholder_section(ctx: &mut ScreenContext<'_>) {
    let heading_key = format!("nav.{}", ctx.state.active_section);
    match ctx.copy.get(&heading_key) {
        Ok(label) => {
            ctx.ui.heading(label);
        }
        Err(error) => {
            ctx.ui.label(error.to_string());
            return;
        }
    }
    ctx.ui.add_space(ctx.tokens.spacing.sm);
    match ctx.copy.get("section.placeholder") {
        Ok(text) => {
            ctx.ui.label(text);
        }
        Err(error) => {
            ctx.ui.label(error.to_string());
        }
    }
}
