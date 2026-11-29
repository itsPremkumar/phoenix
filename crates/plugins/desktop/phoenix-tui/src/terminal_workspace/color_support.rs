use phoenix_tui_render::support::color::{hue_scaled, nearest_cube_index, rgb_to_xterm256};
// The pure 256-color quantization helpers are delegated to the canonical
// implementation in phoenix-tui-render. The capability-detection trio below
// intentionally keeps this module's own CAPABILITY static: the workspace
// detector has extra terminal-specific overrides and must stay a
// self-contained unit.
use ratatui::style::Color;
use std::sync::OnceLock;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorCapability {
    TrueColor,
    Color256,
}

static CAPABILITY: OnceLock<ColorCapability> = OnceLock::new();

pub fn color_capability() -> ColorCapability {
    if cfg!(test) {
        return ColorCapability::TrueColor;
    }
    *CAPABILITY.get_or_init(detect_color_capability)
}

fn fragile_glyph_cache_terminal() -> bool {
    if let Ok(raw) = std::env::var("JCODE_GLYPH_SAFE_MODE") {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => return true,
            "0" | "false" | "no" | "off" => return false,
            _ => {}
        }
    }

    if !cfg!(target_os = "macos") {
        return false;
    }

    match std::env::var("TERM_PROGRAM") {
        Ok(tp) => {
            let tp = tp.to_ascii_lowercase();
            tp == "vscode" || tp == "apple_terminal"
        }
        Err(_) => false,
    }
}

fn detect_color_capability() -> ColorCapability {
    let raw = detect_raw_color_capability();
    if raw == ColorCapability::TrueColor && fragile_glyph_cache_terminal() {
        return ColorCapability::Color256;
    }
    raw
}

fn detect_raw_color_capability() -> ColorCapability {
    if let Ok(val) = std::env::var("COLORTERM") {
        let v = val.to_lowercase();
        if v == "truecolor" || v == "24bit" {
            return ColorCapability::TrueColor;
        }
    }

    if let Ok(term_program) = std::env::var("TERM_PROGRAM") {
        let tp = term_program.to_lowercase();
        if tp == "ghostty"
            || tp == "iterm.app"
            || tp == "wezterm"
            || tp == "warp"
            || tp == "alacritty"
            || tp == "hyper"
        {
            return ColorCapability::TrueColor;
        }
    }

    if std::env::var("GHOSTTY_RESOURCES_DIR").is_ok()
        || std::env::var("GHOSTTY_BIN_DIR").is_ok()
        || std::env::var("WEZTERM_EXECUTABLE").is_ok()
        || std::env::var("WEZTERM_PANE").is_ok()
    {
        return ColorCapability::TrueColor;
    }

    if let Ok(term) = std::env::var("TERM") {
        let t = term.to_lowercase();
        if t.contains("kitty") || t.contains("ghostty") || t.contains("alacritty") {
            return ColorCapability::TrueColor;
        }
        if t.contains("256color") {
            return ColorCapability::Color256;
        }
    }

    ColorCapability::Color256
}

pub fn has_truecolor() -> bool {
    color_capability() == ColorCapability::TrueColor
}

pub fn clear_buf(area: Rect, buf: &mut Buffer) {
    for x in area.left()..area.right() {
        for y in area.top()..area.bottom() {
            buf[(x, y)].reset();
        }
    }
}

#[inline]
pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    if has_truecolor() {
        Color::Rgb(r, g, b)
    } else {
        Color::Indexed(rgb_to_xterm256(r, g, b))
    }
}


const CUBE_VALUES: [u8; 6] = [0, 95, 135, 175, 215, 255];

fn nearest_cube_components(v: u8) -> ([u8; 2], usize) {
    let mut best = 0u8;
    let mut best_dist = u16::MAX;
    for (i, &cv) in CUBE_VALUES.iter().enumerate() {
        let d = (v as i16 - cv as i16).unsigned_abs();
        if d < best_dist {
            best_dist = d;
            best = i as u8;
        }
    }
    let next = best as usize + 1;
    if next < CUBE_VALUES.len() && (v as i16 - CUBE_VALUES[next] as i16).unsigned_abs() == best_dist
    {
        ([best, best + 1], 2)
    } else {
        ([best, best], 1)
    }
}


fn hue_distance(target_hue: i32, r: u8, g: u8, b: u8) -> i32 {
    let d = (target_hue - hue_scaled(r, g, b)).abs();
    d.min(1530 - d)
}


fn cube_index_to_rgb(idx: u16) -> (u8, u8, u8) {
    let bi = (idx % 6) as usize;
    let gi = ((idx / 6) % 6) as usize;
    let ri = (idx / 36) as usize;
    (CUBE_VALUES[ri], CUBE_VALUES[gi], CUBE_VALUES[bi])
}

fn nearest_gray_index(v: u8) -> u8 {
    if v > 243 {
        return 23;
    }
    (((v as i16 - 8 + 5) / 10).clamp(0, 23)) as u8
}

fn gray_index_to_value(idx: u8) -> u8 {
    8 + idx * 10
}

fn color_distance(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> u32 {
    let dr = r1 as i32 - r2 as i32;
    let dg = g1 as i32 - g2 as i32;
    let db = b1 as i32 - b2 as i32;
    (2 * dr * dr + 4 * dg * dg + 3 * db * db) as u32
}

#[inline]
pub fn indexed_to_rgb(idx: u8) -> (u8, u8, u8) {
    crate::style::color::indexed_to_rgb(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pure_black() {
        let idx = rgb_to_xterm256(0, 0, 0);
        assert_eq!(idx, 16);
    }

    #[test]
    fn test_pure_white() {
        let idx = rgb_to_xterm256(255, 255, 255);
        assert_eq!(idx, 231);
    }

    #[test]
    fn test_mid_gray() {
        let idx = rgb_to_xterm256(128, 128, 128);
        assert!(
            (232..=255).contains(&u16::from(idx)),
            "Expected grayscale, got {}",
            idx
        );
    }

    #[test]
    fn test_dim_gray() {
        let idx = rgb_to_xterm256(80, 80, 80);
        assert!(
            (232..=255).contains(&u16::from(idx)),
            "Expected grayscale for dim, got {}",
            idx
        );
    }

    #[test]
    fn test_red() {
        let idx = rgb_to_xterm256(255, 0, 0);
        assert_eq!(idx, 196);
    }

    #[test]
    fn test_green() {
        let idx = rgb_to_xterm256(0, 255, 0);
        assert_eq!(idx, 46);
    }

    #[test]
    fn test_blue() {
        let idx = rgb_to_xterm256(0, 0, 255);
        assert_eq!(idx, 21);
    }

    #[test]
    fn test_rgb_truecolor() {
        let color = Color::Indexed(rgb_to_xterm256(138, 180, 248));
        match color {
            Color::Indexed(n) => assert!(n >= 16, "Should be extended color"),
            _ => panic!("Expected indexed color"),
        }
    }

    #[test]
    fn test_near_colors_are_stable() {
        let a = rgb_to_xterm256(80, 80, 80);
        let b = rgb_to_xterm256(82, 82, 82);
        assert_eq!(a, b, "Similar grays should map to same index");
    }

    #[test]
    fn test_near_neutral_dark_blue_quantizes_to_gray_not_navy() {
        let idx = rgb_to_xterm256(35, 40, 50);
        assert_ne!(idx, 17, "must not snap to saturated navy (0,0,95)");
        assert!(
            (232..=255).contains(&u16::from(idx)),
            "near-neutral dark tone should map to the grayscale ramp, got {idx}"
        );
        let (r, g, b) = indexed_to_rgb(idx);
        assert_eq!((r, g, b), (38, 38, 38), "expected neutral gray ramp entry");
    }

    #[test]
    fn test_light_blue_tint_keeps_blue_cast_on_tie() {
        let idx = rgb_to_xterm256(190, 210, 235);
        let (r, g, b) = indexed_to_rgb(idx);
        assert_eq!(
            (r, g, b),
            (175, 215, 255),
            "light blue should stay blue, not become teal (175,215,215)"
        );
        assert!(b > g, "blue channel must remain dominant over green");
    }
}

#[cfg(test)]
mod fragile_glyph_tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn temp_env_scope(vars: &[(&str, Option<&str>)], body: impl FnOnce()) {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let saved: Vec<(String, Option<String>)> = vars
            .iter()
            .map(|(k, _)| ((*k).to_string(), std::env::var(k).ok()))
            .collect();
        for (k, v) in vars {
            match v {
                Some(val) => unsafe { std::env::set_var(k, val) },
                None => unsafe { std::env::remove_var(k) },
            }
        }
        body();
        for (k, v) in saved {
            match v {
                Some(val) => unsafe { std::env::set_var(&k, val) },
                None => unsafe { std::env::remove_var(&k) },
            }
        }
    }

    #[test]
    fn override_off_forces_truecolor() {
        temp_env_scope(
            &[
                ("JCODE_GLYPH_SAFE_MODE", Some("off")),
                ("TERM_PROGRAM", Some("vscode")),
            ],
            || assert!(!fragile_glyph_cache_terminal()),
        );
    }

    #[test]
    fn override_on_forces_quantize() {
        temp_env_scope(&[("JCODE_GLYPH_SAFE_MODE", Some("on"))], || {
            assert!(fragile_glyph_cache_terminal())
        });
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn detects_vscode_and_apple_terminal() {
        temp_env_scope(
            &[
                ("JCODE_GLYPH_SAFE_MODE", None),
                ("TERM_PROGRAM", Some("vscode")),
            ],
            || assert!(fragile_glyph_cache_terminal()),
        );
        temp_env_scope(
            &[
                ("JCODE_GLYPH_SAFE_MODE", None),
                ("TERM_PROGRAM", Some("Apple_Terminal")),
            ],
            || assert!(fragile_glyph_cache_terminal()),
        );
        temp_env_scope(
            &[
                ("JCODE_GLYPH_SAFE_MODE", None),
                ("TERM_PROGRAM", Some("ghostty")),
            ],
            || assert!(!fragile_glyph_cache_terminal()),
        );
    }
}
