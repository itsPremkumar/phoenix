use phoenix_tui_render::support::color::{
    detect_color_capability_from, detect_raw_color_capability, fragile_glyph_cache_terminal_from,
    rgb_for_capability,
};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use std::sync::OnceLock;

pub use phoenix_tui_render::support::color::ColorCapability;

static CAPABILITY: OnceLock<ColorCapability> = OnceLock::new();

pub fn color_capability() -> ColorCapability {
    if cfg!(test) {
        return ColorCapability::TrueColor;
    }
    *CAPABILITY.get_or_init(detect_color_capability)
}

fn fragile_glyph_cache_terminal() -> bool {
    fragile_glyph_cache_terminal_from(
        std::env::var("JCODE_GLYPH_SAFE_MODE").ok().as_deref(),
        std::env::var("TERM_PROGRAM").ok().as_deref(),
    )
}

fn detect_color_capability() -> ColorCapability {
    detect_color_capability_from(
        detect_raw_color_capability(),
        fragile_glyph_cache_terminal(),
    )
}

pub fn has_truecolor() -> bool {
    color_capability() == ColorCapability::TrueColor
}

pub fn clear_buf(area: Rect, buf: &mut Buffer) {
    phoenix_tui_render::support::color::clear_buf(area, buf);
}

#[inline]
pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    rgb_for_capability(color_capability(), r, g, b)
}

#[inline]
pub fn indexed_to_rgb(idx: u8) -> (u8, u8, u8) {
    crate::style::color::indexed_to_rgb(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_capability_is_truecolor_in_tests() {
        assert_eq!(color_capability(), ColorCapability::TrueColor);
        assert!(has_truecolor());
    }

    #[test]
    fn rgb_delegates_to_truecolor_in_test_mode() {
        assert!(matches!(rgb(138, 180, 248), Color::Rgb(138, 180, 248)));
    }

    #[test]
    fn rgb_for_capability_quantizes_when_forced_to_256() {
        assert!(matches!(
            rgb_for_capability(ColorCapability::Color256, 138, 180, 248),
            Color::Indexed(_)
        ));
    }

    #[test]
    fn jcode_glyph_safe_mode_wrapper_controls_detection() {
        assert!(!fragile_glyph_cache_terminal_from(
            Some("off"),
            Some("vscode")
        ));
        assert!(fragile_glyph_cache_terminal_from(Some("on"), None));
        assert_eq!(
            detect_color_capability_from(
                ColorCapability::TrueColor,
                fragile_glyph_cache_terminal_from(Some("on"), Some("vscode")),
            ),
            ColorCapability::Color256
        );
    }

    #[test]
    fn quantization_helpers_delegate_to_render_owner() {
        assert_eq!(
            phoenix_tui_render::support::color::rgb_to_xterm256(255, 0, 0),
            196
        );
    }
}
