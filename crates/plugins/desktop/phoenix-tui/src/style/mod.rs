pub mod color;
pub mod harmony;
pub mod palette;
pub mod theme;
pub mod theme_mode;

pub use color::{clear_buf, color_capability, has_truecolor, indexed_to_rgb, rgb, ColorCapability};
pub use harmony::{analyze as analyze_harmony, analyze_active, Criterion, HarmonyReport, Oklab};
pub use palette::{palette, role_color, set_palette, Palette, Role, ALL_ROLES};
pub use theme_mode::{
    adapt_buffer, adapt_buffer_for_display, adapt_buffer_for_theme, adapt_color_for_theme,
    adapt_foreground_for_display, adapt_foreground_for_theme, is_light_theme, set_theme_mode,
    theme_mode, ThemeMode,
};

#[cfg(test)]
pub(crate) static STYLE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn restore_terminal_quietly() {
    if let Err(error) = ratatui::try_restore() {
        tracing::warn!("failed to restore terminal: {error}");
    }
}
