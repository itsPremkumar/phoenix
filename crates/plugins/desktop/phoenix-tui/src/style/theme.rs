use crate::style::color;
use crate::style::color::rgb;
use ratatui::prelude::*;

pub fn user_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::User)
}
pub fn ai_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Ai)
}
pub fn tool_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Tool)
}
pub fn file_link_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::FileLink)
}
pub fn dim_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Dim)
}
pub fn accent_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Accent)
}
pub fn system_message_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::System)
}
pub fn queued_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Queued)
}
pub fn asap_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Asap)
}
pub fn pending_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Pending)
}
pub fn user_text() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::UserText)
}
pub fn user_bg() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::UserBg)
}
pub fn ai_text() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::AiText)
}
pub fn header_icon_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::HeaderIcon)
}
pub fn header_name_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::HeaderName)
}
pub fn header_session_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::HeaderSession)
}

pub fn success_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Success)
}
pub fn warning_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Warning)
}
pub fn error_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Error)
}
pub fn info_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Info)
}
pub fn border_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::Border)
}
pub fn selection_bg_color() -> Color {
    crate::style::palette::role_color(crate::style::palette::Role::SelectionBg)
}

const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub const LIVENESS_INDICATOR_FPS: f32 = 1.5;

pub const LIVENESS_SPINNER_FPS: f32 = 12.5;

pub fn spinner_frame_index(elapsed: f32, fps: f32) -> usize {
    ((elapsed * fps) as usize) % SPINNER_FRAMES.len()
}

pub fn spinner_frame(elapsed: f32, fps: f32) -> &'static str {
    SPINNER_FRAMES[spinner_frame_index(elapsed, fps)]
}

pub fn is_activity_indicator_frame(symbol: &str) -> bool {
    SPINNER_FRAMES.contains(&symbol)
}

pub fn activity_indicator_frame_index(
    elapsed: f32,
    fps: f32,
    enable_decorative_animations: bool,
) -> usize {
    if enable_decorative_animations {
        spinner_frame_index(elapsed, fps)
    } else {
        spinner_frame_index(elapsed, LIVENESS_SPINNER_FPS)
    }
}

pub fn activity_indicator(
    elapsed: f32,
    fps: f32,
    enable_decorative_animations: bool,
) -> &'static str {
    SPINNER_FRAMES[activity_indicator_frame_index(elapsed, fps, enable_decorative_animations)]
}

pub fn color_to_floats(c: Color, fallback: (f32, f32, f32)) -> (f32, f32, f32) {
    match c {
        Color::Rgb(r, g, b) => (r as f32, g as f32, b as f32),
        Color::Indexed(n) => {
            let (r, g, b) = color::indexed_to_rgb(n);
            (r as f32, g as f32, b as f32)
        }
        _ => fallback,
    }
}

pub fn blend_color(from: Color, to: Color, t: f32) -> Color {
    let (fr, fg, fb) = color_to_floats(from, (80.0, 80.0, 80.0));
    let (tr, tg, tb) = color_to_floats(to, (200.0, 200.0, 200.0));
    let r = fr + (tr - fr) * t;
    let g = fg + (tg - fg) * t;
    let b = fb + (tb - fb) * t;
    rgb(
        r.clamp(0.0, 255.0) as u8,
        g.clamp(0.0, 255.0) as u8,
        b.clamp(0.0, 255.0) as u8,
    )
}

pub fn rainbow_prompt_color(distance: usize) -> Color {
    const RAINBOW: [(u8, u8, u8); 7] = [
        (255, 80, 80),
        (255, 160, 80),
        (255, 230, 80),
        (80, 220, 100),
        (80, 200, 220),
        (100, 140, 255),
        (180, 100, 255),
    ];

    const GRAY: (u8, u8, u8) = (80, 80, 80);

    let decay = (-0.4 * distance as f32).exp();

    let rainbow_idx = distance.min(RAINBOW.len() - 1);
    let (r, g, b) = RAINBOW[rainbow_idx];

    let blend = |rainbow: u8, gray: u8| -> u8 {
        (rainbow as f32 * decay + gray as f32 * (1.0 - decay)) as u8
    };

    rgb(blend(r, GRAY.0), blend(g, GRAY.1), blend(b, GRAY.2))
}

pub fn prompt_entry_color(base: Color, t: f32) -> Color {
    let peak = rgb(255, 230, 120);
    let phase = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
    blend_color(base, peak, phase.clamp(0.0, 1.0) * 0.7)
}

pub fn prompt_entry_bg_color(base: Color, t: f32) -> Color {
    let spotlight = rgb(58, 66, 82);
    let ease_in = 1.0 - (1.0 - t).powi(3);
    let ease_out = (1.0 - t).powi(2);
    let phase = (ease_in * ease_out * 1.65).clamp(0.0, 1.0);
    blend_color(base, spotlight, phase * 0.85)
}

pub fn prompt_entry_shimmer_color(base: Color, pos: f32, t: f32) -> Color {
    let travel = (t * 1.15).clamp(0.0, 1.0);
    let width = 0.18;
    let dist = (pos - travel).abs();
    let shimmer = (1.0 - (dist / width).clamp(0.0, 1.0)).powf(2.2);
    let pulse = (1.0 - t).powf(0.55);
    let highlight = rgb(255, 248, 210);
    blend_color(base, highlight, shimmer * pulse * 0.7)
}

pub fn animated_tool_color(elapsed: f32, enable_decorative_animations: bool) -> Color {
    if !enable_decorative_animations {
        return tool_color();
    }

    let t = (elapsed * 2.0).sin() * 0.5 + 0.5;

    let r = (80.0 + t * 106.0) as u8;
    let g = (200.0 - t * 61.0) as u8;
    let b = (220.0 + t * 35.0) as u8;

    rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spinner_frames_are_circular_braille_sequence() {
        assert_eq!(
            SPINNER_FRAMES,
            &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"]
        );
        assert!(is_activity_indicator_frame("⠋"));
        assert!(is_activity_indicator_frame("⠏"));
        assert!(!is_activity_indicator_frame("/"));
    }

    #[test]
    fn spinner_frame_wraps_at_sequence_length() {
        let fps = 10.0;
        assert_eq!(spinner_frame(0.0, fps), "⠋");
        assert_eq!(spinner_frame(0.9, fps), "⠏");
        assert_eq!(spinner_frame(1.0, fps), "⠋");
    }

    #[test]
    fn activity_indicator_still_advances_without_decorative_animations() {
        let first = activity_indicator(0.0, 12.5, false);
        let later = activity_indicator(1.0, 12.5, false);
        assert!(SPINNER_FRAMES.contains(&first));
        assert_ne!(
            first, later,
            "liveness spinner should advance within one second"
        );
    }

    #[test]
    fn liveness_spinner_advances_smoothly_within_a_few_frames() {
        let frame_at = |elapsed: f32| activity_indicator(elapsed, 12.5, false);
        assert_ne!(
            frame_at(0.0),
            frame_at(0.08),
            "liveness spinner should advance every fast-path tick (80ms)"
        );
        const {
            assert!(
                LIVENESS_SPINNER_FPS >= 8.0,
                "liveness spinner should animate at a smooth, responsive rate"
            );
        }
    }
}
