use std::path::Path;

use ui_design::theme::ThemeLoader;
use ui_design::tokens::{Rgb, TokenError, TokenSet};

const DARK_THEME: &str = include_str!("../../../config/themes/phoenix-dark.toml");
const LIGHT_THEME: &str = include_str!("../../../config/themes/phoenix-light.toml");

fn theme_directory() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/themes")
}

#[test]
fn shipped_dark_theme_parses() -> Result<(), TokenError> {
    let tokens = TokenSet::from_toml(DARK_THEME)?;
    tokens.validate()
}

#[test]
fn shipped_light_theme_parses() -> Result<(), TokenError> {
    let tokens = TokenSet::from_toml(LIGHT_THEME)?;
    tokens.validate()
}

#[test]
fn missing_color_names_the_field() -> Result<(), TokenError> {
    let source = DARK_THEME;
    let intact = TokenSet::from_toml(source)?;
    assert!(intact.validate().is_ok());
    let broken = source
        .lines()
        .filter(|line| !line.starts_with("surface_raised"))
        .collect::<Vec<_>>()
        .join("\n");
    let error = TokenSet::from_toml(&broken);
    assert!(matches!(
        error,
        Err(TokenError::Parse { .. } | TokenError::Missing { .. })
    ));
    if let Err(error) = error {
        assert!(error.to_string().contains("surface_raised"));
    }
    Ok(())
}

#[test]
fn missing_section_is_reported_with_its_path() {
    let error = TokenSet::from_toml("name = \"broken\"\n");
    assert!(matches!(error, Err(TokenError::Missing { ref path }) if path == "color"));
}

#[test]
fn negative_spacing_is_invalid() -> Result<(), TokenError> {
    let mut tokens = TokenSet::from_toml(DARK_THEME)?;
    tokens.spacing.sm = -1.0;
    assert!(matches!(
        tokens.validate(),
        Err(TokenError::Invalid { ref path, .. }) if path == "spacing.sm"
    ));
    Ok(())
}

#[test]
fn theme_loader_reads_the_shipped_dark_theme() -> Result<(), TokenError> {
    let theme = ThemeLoader::new(&theme_directory()).load("phoenix-dark")?;
    assert_eq!(theme.name, "phoenix-dark");
    Ok(())
}

#[test]
fn theme_loader_reports_a_missing_file_with_its_path() {
    let error = ThemeLoader::new(&theme_directory()).load("does-not-exist");
    assert!(matches!(
        error,
        Err(TokenError::Read { ref path, .. }) if path.ends_with("does-not-exist.toml")
    ));
}

#[test]
fn hex_colors_parse_strictly() {
    assert_eq!(
        Rgb::from_hex("#0b0e13"),
        Some(Rgb {
            r: 11,
            g: 14,
            b: 19
        })
    );
    assert_eq!(Rgb::from_hex("0b0e13"), None);
    assert_eq!(Rgb::from_hex("#0b0e1"), None);
    assert_eq!(Rgb::from_hex("#0b0e1g"), None);
}
