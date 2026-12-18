//! Accessible widget primitives composed from design tokens.
//!
//! Every primitive paints only with values from [`TokenSet`] and registers an
//! `AccessKit` role and label through [`egui::Response::widget_info`], so
//! screens composed from them stay reachable for assistive technology and for
//! `egui_kittest` queries.

mod badge;
mod button;
mod modal;
mod search_field;
mod status_dot;
mod tabs;
mod toast;
mod toolbar;

pub use badge::badge;
pub use button::button;
pub use modal::modal;
pub use search_field::search_field;
pub use status_dot::status_dot;
pub use tabs::tabs;
pub use toast::toast;
pub use toolbar::toolbar;

use egui::{Color32, FontFamily, FontId};

use crate::tokens::{Rgb, TextStyle, TokenSet};

/// Width of a hairline border in logical pixels.
///
/// Stroke widths are structural rather than themed: the token set carries
/// colors and radii, while a hairline stays one physical pixel at every scale.
pub(crate) const HAIRLINE: f32 = 1.0;

/// Width of the keyboard focus ring in logical pixels.
pub(crate) const FOCUS_RING_WIDTH: f32 = 2.0;

/// Semantic color of a state, badge or notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tone {
    /// Quiet, non-committal state.
    Neutral,
    /// Brand or navigation emphasis.
    Accent,
    /// Completed or healthy state.
    Success,
    /// Attention-needed state.
    Warning,
    /// Failed or destructive state.
    Danger,
}

/// The visual weight and intent of a [`button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonKind {
    /// The main action of a view.
    Primary,
    /// A supporting action.
    Secondary,
    /// A borderless, low-emphasis action.
    Ghost,
    /// A destructive action.
    Danger,
}

/// Connection or agent state rendered by [`status_dot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// Reachable and healthy.
    Online,
    /// Reachable but working.
    Busy,
    /// Reachable and waiting.
    Idle,
    /// Not reachable.
    Offline,
    /// No state has been reported.
    Unknown,
}

impl Status {
    /// Human-readable state name, also used as the accessible label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Busy => "Busy",
            Self::Idle => "Idle",
            Self::Offline => "Offline",
            Self::Unknown => "Unknown",
        }
    }

    /// Token color that represents this state.
    pub(crate) fn color(self, tokens: &TokenSet) -> Color32 {
        match self {
            Self::Online => color(tokens.color.success),
            Self::Busy => color(tokens.color.warning),
            Self::Idle => color(tokens.color.accent),
            Self::Offline => color(tokens.color.text_muted),
            Self::Unknown => color(tokens.color.text_disabled),
        }
    }
}

/// One selectable entry in a [`tabs`] strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabItem {
    /// Stable identity, used as the widget id across frames.
    pub id: String,
    /// Resolved, already-localized label.
    pub label: String,
}

/// A transient notification rendered by [`toast`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    /// Resolved, already-localized message.
    pub message: String,
    /// Semantic tone of the notification.
    pub tone: Tone,
}

/// Outcome of one [`modal`] frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModalResponse {
    /// Whether the dialog should stay open after this frame.
    pub open: bool,
    /// Whether the user asked to dismiss it (backdrop click or Escape).
    pub close_requested: bool,
}

/// Converts a theme color into an egui color.
pub(crate) fn color(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.r, rgb.g, rgb.b)
}

/// Token color that represents `tone`.
pub(crate) fn tone_color(tokens: &TokenSet, tone: Tone) -> Color32 {
    match tone {
        Tone::Neutral => color(tokens.color.text_muted),
        Tone::Accent => color(tokens.color.accent),
        Tone::Success => color(tokens.color.success),
        Tone::Warning => color(tokens.color.warning),
        Tone::Danger => color(tokens.color.danger),
    }
}

/// Body font resolved from the theme's typography tokens.
pub(crate) fn body_font(ui: &egui::Ui, tokens: &TokenSet) -> FontId {
    font(ui, &tokens.typography.body)
}

/// Title font resolved from the theme's typography tokens.
pub(crate) fn title_font(ui: &egui::Ui, tokens: &TokenSet) -> FontId {
    font(ui, &tokens.typography.title)
}

fn font(ui: &egui::Ui, style: &TextStyle) -> FontId {
    FontId::new(style.size, font_family(ui, &style.family))
}

/// Resolves a theme font family when it is installed, else egui's proportional family.
///
/// `epaint` panics when a named family was never registered, so an uninstalled
/// family must not be requested; installing theme fonts is the font provider's
/// job, not a primitive's.
fn font_family(ui: &egui::Ui, family: &str) -> FontFamily {
    let installed =
        ui.ctx().fonts(|fonts| {
            fonts.definitions().families.keys().any(
                |candidate| matches!(candidate, FontFamily::Name(name) if name.as_ref() == family),
            )
        });
    if installed {
        FontFamily::Name(family.into())
    } else {
        FontFamily::Proportional
    }
}
