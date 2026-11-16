use ratatui::style::Color;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    User,
    Ai,
    Tool,
    FileLink,
    Dim,
    Accent,
    System,
    Queued,
    Asap,
    Pending,
    UserText,
    UserBg,
    AiText,
    HeaderIcon,
    HeaderName,
    HeaderSession,
    Success,
    Warning,
    Error,
    Info,
    Border,
    SelectionBg,
}

pub const ALL_ROLES: &[Role] = &[
    Role::User,
    Role::Ai,
    Role::Tool,
    Role::FileLink,
    Role::Dim,
    Role::Accent,
    Role::System,
    Role::Queued,
    Role::Asap,
    Role::Pending,
    Role::UserText,
    Role::UserBg,
    Role::AiText,
    Role::HeaderIcon,
    Role::HeaderName,
    Role::HeaderSession,
    Role::Success,
    Role::Warning,
    Role::Error,
    Role::Info,
    Role::Border,
    Role::SelectionBg,
];

impl Role {
    pub const fn key(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Ai => "ai",
            Role::Tool => "tool",
            Role::FileLink => "file_link",
            Role::Dim => "dim",
            Role::Accent => "accent",
            Role::System => "system",
            Role::Queued => "queued",
            Role::Asap => "asap",
            Role::Pending => "pending",
            Role::UserText => "user_text",
            Role::UserBg => "user_bg",
            Role::AiText => "ai_text",
            Role::HeaderIcon => "header_icon",
            Role::HeaderName => "header_name",
            Role::HeaderSession => "header_session",
            Role::Success => "success",
            Role::Warning => "warning",
            Role::Error => "error",
            Role::Info => "info",
            Role::Border => "border",
            Role::SelectionBg => "selection_bg",
        }
    }

    pub fn from_key(key: &str) -> Option<Role> {
        let normalized = key.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        ALL_ROLES
            .iter()
            .copied()
            .find(|role| role.key() == normalized)
    }

    pub const fn default_rgb(self) -> (u8, u8, u8) {
        match self {
            Role::User => (138, 180, 248),
            Role::Ai => (129, 199, 132),
            Role::Tool => (120, 120, 120),
            Role::FileLink => (180, 200, 255),
            Role::Dim => (80, 80, 80),
            Role::Accent => (186, 139, 255),
            Role::System => (255, 170, 220),
            Role::Queued => (255, 193, 7),
            Role::Asap => (110, 210, 255),
            Role::Pending => (140, 140, 140),
            Role::UserText => (245, 245, 255),
            Role::UserBg => (35, 40, 50),
            Role::AiText => (220, 220, 215),
            Role::HeaderIcon => (120, 210, 230),
            Role::HeaderName => (190, 210, 235),
            Role::HeaderSession => (255, 255, 255),
            Role::Success => (100, 200, 100),
            Role::Warning => (255, 200, 100),
            Role::Error => (255, 100, 100),
            Role::Info => (140, 180, 255),
            Role::Border => (100, 100, 110),
            Role::SelectionBg => (60, 60, 80),
        }
    }

    pub const fn is_background(self) -> bool {
        matches!(self, Role::UserBg | Role::SelectionBg)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    entries: [(u8, u8, u8); ALL_ROLES.len()],
    overridden: [bool; ALL_ROLES.len()],
}

impl Default for Palette {
    fn default() -> Self {
        let mut entries = [(0, 0, 0); ALL_ROLES.len()];
        for (slot, role) in entries.iter_mut().zip(ALL_ROLES) {
            *slot = role.default_rgb();
        }
        Self {
            entries,
            overridden: [false; ALL_ROLES.len()],
        }
    }
}

fn index_of(role: Role) -> usize {
    ALL_ROLES
        .iter()
        .position(|candidate| *candidate == role)
        .unwrap_or(0)
}

impl Palette {
    pub fn rgb(&self, role: Role) -> (u8, u8, u8) {
        self.entries[index_of(role)]
    }

    pub fn color(&self, role: Role) -> Color {
        let (r, g, b) = self.rgb(role);
        crate::style::color::rgb(r, g, b)
    }

    pub fn is_overridden(&self, role: Role) -> bool {
        self.overridden[index_of(role)]
    }

    pub fn set(&mut self, role: Role, rgb: (u8, u8, u8)) {
        let index = index_of(role);
        self.entries[index] = rgb;
        self.overridden[index] = true;
    }

    pub fn has_overrides(&self) -> bool {
        self.overridden.iter().any(|flag| *flag)
    }

    pub fn from_pairs<'a, I>(pairs: I) -> (Self, Vec<String>)
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut palette = Self::default();
        let mut errors = Vec::new();
        for (key, value) in pairs {
            match (Role::from_key(key), parse_hex(value)) {
                (Some(role), Some(rgb)) => palette.set(role, rgb),
                (None, _) => errors.push(format!("unknown color role '{key}'")),
                (Some(role), None) => errors.push(format!(
                    "invalid color '{value}' for '{}' (expected #rrggbb)",
                    role.key()
                )),
            }
        }
        (palette, errors)
    }
}

pub fn parse_hex(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.trim().trim_start_matches('#');
    let byte = |slice: &str| u8::from_str_radix(slice, 16).ok();
    match hex.len() {
        3 => {
            let mut chars = hex.chars();
            let mut next = || {
                let c = chars.next()?;
                byte(&format!("{c}{c}"))
            };
            Some((next()?, next()?, next()?))
        }
        6 => Some((byte(&hex[0..2])?, byte(&hex[2..4])?, byte(&hex[4..6])?)),
        _ => None,
    }
}

pub fn to_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

static ACTIVE: RwLock<Option<Palette>> = RwLock::new(None);

static HAS_OVERRIDES: AtomicBool = AtomicBool::new(false);

pub fn set_palette(palette: Palette) {
    let mut active = ACTIVE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *active = Some(palette);
    drop(active);
    HAS_OVERRIDES.store(palette.has_overrides(), Ordering::Relaxed);
}

pub fn palette() -> Palette {
    (*ACTIVE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner()))
    .unwrap_or_default()
}

pub(crate) fn configured_palette() -> Option<Palette> {
    HAS_OVERRIDES.load(Ordering::Relaxed).then(palette)
}

pub(crate) fn configured_native_color(palette: &Palette, color: Color) -> Option<Color> {
    let rgb = match color {
        Color::Reset => return None,
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Indexed(index) => crate::style::color::indexed_to_rgb(index),
        named => {
            let mapped = remap_named_with(palette, named);
            return (mapped != named).then_some(mapped);
        }
    };
    let role = ALL_ROLES.iter().copied().find(|role| {
        if !palette.is_overridden(*role) {
            return false;
        }
        let (r, g, b) = role.default_rgb();
        match color {
            Color::Indexed(index) => {
                role.default_rgb() == rgb || crate::style::color::rgb_to_xterm256(r, g, b) == index
            }
            _ => role.default_rgb() == rgb,
        }
    })?;
    let (r, g, b) = palette.rgb(role);
    Some(crate::style::color::rgb(r, g, b))
}

pub fn role_color(role: Role) -> Color {
    let (r, g, b) = role.default_rgb();
    crate::style::color::rgb(r, g, b)
}

pub fn remap_named_with(palette: &Palette, color: Color) -> Color {
    let role = match color {
        Color::Red | Color::LightRed => Role::Error,
        Color::Green | Color::LightGreen => Role::Success,
        Color::Yellow | Color::LightYellow => Role::Warning,
        Color::Blue | Color::LightBlue => Role::Info,
        Color::Magenta | Color::LightMagenta => Role::Accent,
        Color::Cyan | Color::LightCyan => Role::HeaderIcon,
        Color::White => Role::AiText,
        Color::Gray | Color::DarkGray => Role::Dim,
        Color::Black => Role::UserBg,
        _ => return color,
    };
    if !palette.is_overridden(role) {
        return color;
    }
    let (r, g, b) = palette.rgb(role);
    crate::style::color::rgb(r, g, b)
}

const FAMILY_RADIUS: f32 = 0.16;

pub fn role_for_rendered(color: Color) -> Option<Role> {
    let rgb = match color {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Indexed(index) => crate::style::color::indexed_to_rgb(index),
        _ => return None,
    };
    let source = crate::style::harmony::Oklab::from_rgb(rgb);
    let mut best: Option<(f32, Role)> = None;
    for role in ALL_ROLES.iter().copied() {
        let distance = source.distance(crate::style::harmony::Oklab::from_rgb(role.default_rgb()));
        if distance <= FAMILY_RADIUS && best.is_none_or(|(previous, _)| distance < previous) {
            best = Some((distance, role));
        }
    }
    best.map(|(_, role)| role)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_has_a_unique_key_and_roundtrips() {
        let mut keys = std::collections::HashSet::new();
        for role in ALL_ROLES.iter().copied() {
            assert!(keys.insert(role.key()), "duplicate key {}", role.key());
            assert_eq!(Role::from_key(role.key()), Some(role));
            assert_eq!(Role::from_key(&role.key().replace('_', "-")), Some(role));
        }
    }

    #[test]
    fn every_role_is_indexable() {
        for (expected, role) in ALL_ROLES.iter().copied().enumerate() {
            assert_eq!(
                index_of(role),
                expected,
                "{} must be listed in ALL_ROLES at its own index",
                role.key()
            );
        }
    }

    #[test]
    fn parses_hex_in_common_spellings() {
        assert_eq!(parse_hex("#8ab4f8"), Some((138, 180, 248)));
        assert_eq!(parse_hex("8AB4F8"), Some((138, 180, 248)));
        assert_eq!(parse_hex("#fff"), Some((255, 255, 255)));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("nope"), None);
    }

    #[test]
    fn default_palette_matches_historical_values() {
        let palette = Palette::default();
        assert_eq!(palette.rgb(Role::User), (138, 180, 248));
        assert!(!palette.has_overrides());
    }

    #[test]
    fn only_exact_role_defaults_follow_an_override() {
        let mut palette = Palette::default();
        palette.set(Role::Warning, (80, 220, 120));
        let (r, g, b) = Role::Warning.default_rgb();
        assert_eq!(
            configured_native_color(&palette, Color::Rgb(r, g, b)),
            Some(crate::style::color::rgb(80, 220, 120))
        );
        assert_eq!(
            configured_native_color(&palette, Color::Rgb(200, 150, 70)),
            None
        );
        assert_eq!(
            configured_native_color(&Palette::default(), Color::Rgb(r, g, b)),
            None
        );
    }

    #[test]
    fn quantized_role_defaults_follow_an_override() {
        let mut overridden = 0;
        for role in ALL_ROLES.iter().copied() {
            let mut palette = Palette::default();
            palette.set(role, (1, 2, 3));
            let (r, g, b) = role.default_rgb();
            let quantized = Color::Indexed(crate::style::color::rgb_to_xterm256(r, g, b));
            assert_eq!(
                configured_native_color(&palette, quantized),
                Some(crate::style::color::rgb(1, 2, 3)),
                "{} override dropped for its quantized default",
                role.key()
            );
            overridden += 1;
        }
        assert_eq!(overridden, ALL_ROLES.len());
        let (r, g, b) = Role::Warning.default_rgb();
        assert_eq!(
            configured_native_color(
                &Palette::default(),
                Color::Indexed(crate::style::color::rgb_to_xterm256(r, g, b))
            ),
            None
        );
    }

    #[test]
    fn from_pairs_reports_errors_without_dropping_valid_entries() {
        let (palette, errors) = Palette::from_pairs([
            ("accent", "#ff0000"),
            ("bogus", "#00ff00"),
            ("ai", "not-a-color"),
        ]);
        assert_eq!(palette.rgb(Role::Accent), (255, 0, 0));
        assert_eq!(palette.rgb(Role::Ai), Role::Ai.default_rgb());
        assert_eq!(errors.len(), 2);
    }
}

#[cfg(test)]
mod buffer_tests {
    use super::*;
    use crate::style::theme_mode::{ThemeMode, adapt_buffer_for_display};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    use crate::style::STYLE_TEST_LOCK as TEST_LOCK;

    fn with_palette(palette: Palette, body: impl FnOnce()) {
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                set_palette(Palette::default());
            }
        }
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = Restore;
        crate::style::color::pin_truecolor_for_tests();
        set_palette(palette);
        body();
    }

    fn buffer_with(colors: &[Color]) -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, colors.len() as u16, 1));
        for (cell, color) in buf.content.iter_mut().zip(colors) {
            cell.fg = *color;
        }
        buf
    }

    #[test]
    fn default_palette_leaves_the_frame_untouched() {
        with_palette(Palette::default(), || {
            crate::style::theme_mode::set_theme_mode(ThemeMode::Dark);
            let original = buffer_with(&[
                Color::Rgb(255, 200, 100),
                Color::White,
                Color::Indexed(42),
                Color::Reset,
            ]);
            let mut adapted = original.clone();
            adapt_buffer_for_display(&mut adapted);
            assert_eq!(adapted, original);
        });
    }

    #[test]
    fn configured_role_recolors_role_cells_and_named_colors_only() {
        let mut palette = Palette::default();
        palette.set(Role::Error, (10, 80, 240));
        with_palette(palette, || {
            crate::style::theme_mode::set_theme_mode(ThemeMode::Dark);
            let mut buf = buffer_with(&[
                role_color(Role::Error),
                Color::Red,
                Color::Rgb(40, 200, 90),
                Color::Reset,
            ]);
            adapt_buffer_for_display(&mut buf);

            assert_eq!(buf.content[0].fg, crate::style::color::rgb(10, 80, 240));
            assert_eq!(buf.content[1].fg, crate::style::color::rgb(10, 80, 240));
            assert_eq!(
                buf.content[2].fg,
                crate::style::color::rgb(40, 200, 90),
                "an untagged literal must not follow any role"
            );
            assert_eq!(buf.content[3].fg, Color::Reset, "Reset must be preserved");
        });
    }

    #[test]
    fn palette_substitution_is_idempotent() {
        let mut palette = Palette::default();
        palette.set(Role::Warning, (90, 220, 130));
        with_palette(palette, || {
            crate::style::theme_mode::set_theme_mode(ThemeMode::Dark);
            let mut once = buffer_with(&[role_color(Role::Warning)]);
            adapt_buffer_for_display(&mut once);
            let mut twice = once.clone();
            adapt_buffer_for_display(&mut twice);
            assert_eq!(
                once, twice,
                "a second palette pass must not shift colors again"
            );
        });
    }
}

#[cfg(test)]
mod light_theme_interaction {
    use super::*;
    use crate::style::theme_mode::{ThemeMode, adapt_buffer_for_display};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    #[test]
    fn configured_colors_survive_the_light_theme_pass() {
        let _lock = crate::style::STYLE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                set_palette(Palette::default());
                crate::style::theme_mode::set_theme_mode(ThemeMode::Dark);
            }
        }
        let _restore = Restore;
        crate::style::theme_mode::set_theme_mode(ThemeMode::Light);

        let chosen = (171, 60, 58);
        let mut palette = Palette::default();
        palette.set(Role::Error, chosen);
        set_palette(palette);

        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.content[0].fg = Color::Rgb(255, 100, 100);
        adapt_buffer_for_display(&mut buf);

        let rendered = match buf.content[0].fg {
            Color::Rgb(r, g, b) => (r, g, b),
            Color::Indexed(index) => crate::style::color::indexed_to_rgb(index),
            other => panic!("expected a concrete color, got {other:?}"),
        };
        assert_eq!(
            rendered, chosen,
            "the user's configured color must reach the terminal unmodified"
        );

        let roles = [
            (Role::Tool, (171, 60, 58)),
            (Role::Dim, (20, 80, 100)),
            (Role::Pending, (125, 64, 110)),
        ];
        let mut palette = Palette::default();
        for (role, chosen) in roles {
            palette.set(role, chosen);
        }
        palette.set(Role::UserBg, (232, 235, 238));
        set_palette(palette);
        for background in [Color::Reset, role_color(Role::UserBg)] {
            let mut buf = Buffer::empty(Rect::new(0, 0, 3, 1));
            for (cell, (role, _)) in buf.content.iter_mut().zip(roles) {
                cell.fg = role_color(role);
                cell.bg = background;
            }
            adapt_buffer_for_display(&mut buf);
            for (cell, (_, (r, g, b))) in buf.content.iter().zip(roles) {
                assert_eq!(cell.fg, crate::style::color::rgb(r, g, b));
                if background != Color::Reset {
                    assert_eq!(cell.bg, crate::style::color::rgb(232, 235, 238));
                }
            }
        }
    }
}

#[cfg(test)]
mod named_colors {
    use super::*;

    #[test]
    fn every_named_color_used_by_the_tui_is_configurable() {
        let used = [
            Color::White,
            Color::Black,
            Color::Gray,
            Color::DarkGray,
            Color::Red,
            Color::Green,
            Color::Yellow,
            Color::Blue,
            Color::Magenta,
            Color::Cyan,
            Color::LightRed,
            Color::LightGreen,
            Color::LightYellow,
            Color::LightBlue,
            Color::LightMagenta,
            Color::LightCyan,
        ];

        let mut palette = Palette::default();
        for role in ALL_ROLES.iter().copied() {
            let (r, g, b) = role.default_rgb();
            palette.set(role, (r.wrapping_add(40), g, b));
        }

        for color in used {
            assert_ne!(
                remap_named_with(&palette, color),
                color,
                "{color:?} is used by the TUI but maps to no role, so a user cannot change it"
            );
        }
    }

    #[test]
    fn reset_is_never_substituted() {
        let mut palette = Palette::default();
        for role in ALL_ROLES.iter().copied() {
            palette.set(role, (1, 2, 3));
        }
        assert_eq!(remap_named_with(&palette, Color::Reset), Color::Reset);
    }
}

#[cfg(test)]
mod default_palette_is_frozen {
    use super::*;

    const HAND_TUNED: &[(Role, (u8, u8, u8))] = &[
        (Role::User, (138, 180, 248)),
        (Role::Ai, (129, 199, 132)),
        (Role::Tool, (120, 120, 120)),
        (Role::FileLink, (180, 200, 255)),
        (Role::Dim, (80, 80, 80)),
        (Role::Accent, (186, 139, 255)),
        (Role::System, (255, 170, 220)),
        (Role::Queued, (255, 193, 7)),
        (Role::Asap, (110, 210, 255)),
        (Role::Pending, (140, 140, 140)),
        (Role::UserText, (245, 245, 255)),
        (Role::UserBg, (35, 40, 50)),
        (Role::AiText, (220, 220, 215)),
        (Role::HeaderIcon, (120, 210, 230)),
        (Role::HeaderName, (190, 210, 235)),
        (Role::HeaderSession, (255, 255, 255)),
        (Role::Success, (100, 200, 100)),
        (Role::Warning, (255, 200, 100)),
        (Role::Error, (255, 100, 100)),
        (Role::Info, (140, 180, 255)),
        (Role::Border, (100, 100, 110)),
        (Role::SelectionBg, (60, 60, 80)),
    ];

    #[test]
    fn every_role_keeps_its_hand_tuned_default() {
        for (role, expected) in HAND_TUNED.iter().copied() {
            assert_eq!(
                role.default_rgb(),
                expected,
                "{} changed from its hand-tuned default {expected:?}. If this is intentional, \
                 update HAND_TUNED too and understand that every existing user's colors change.",
                role.key()
            );
        }
        assert_eq!(
            HAND_TUNED.len(),
            ALL_ROLES.len(),
            "a role was added or removed without recording its hand-tuned default"
        );
    }

    #[test]
    fn unconfigured_palette_resolves_to_the_hand_tuned_table() {
        let palette = Palette::default();
        for (role, expected) in HAND_TUNED.iter().copied() {
            assert_eq!(palette.rgb(role), expected, "{}", role.key());
            assert!(
                !palette.is_overridden(role),
                "{} must not be marked as user-configured by default",
                role.key()
            );
        }
        assert!(
            !palette.has_overrides(),
            "the default palette must claim no overrides, or literal remapping would engage"
        );
    }

    #[test]
    fn generating_and_scoring_do_not_disturb_the_default() {
        let before = Palette::default();
        let _generated = crate::style::harmony::generate_from_seed((138, 180, 248), (18, 18, 18));
        let _report = crate::style::harmony::analyze(&before, (18, 18, 18));
        assert_eq!(
            Palette::default(),
            before,
            "the default palette must be immutable"
        );
        for (role, expected) in HAND_TUNED.iter().copied() {
            assert_eq!(role.default_rgb(), expected, "{}", role.key());
        }
    }
}
