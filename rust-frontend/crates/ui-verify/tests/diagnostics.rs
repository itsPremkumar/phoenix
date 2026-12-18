//! Diagnostics tests driven by recorded semantic trees.
//!
//! Fixtures are plain JSON trees under `[verification] fixture_dir`, so these
//! tests do not need a GPU or a running app.

use std::error::Error;
use std::path::PathBuf;

use ui_core::config::UiConfig;
use ui_design::theme::ThemeLoader;
use ui_design::tokens::TokenSet;
use ui_verify::diagnostics::{DiagnosticCode, diagnose, enabled_codes};
use ui_verify::harness::{TreeNode, repo_root};

/// Subdirectory of the configured fixture directory holding screen trees.
const SCREEN_DIR: &str = "screens";

fn screen_path(name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let config = UiConfig::defaults()?;
    Ok(repo_root()?
        .join(&config.verification.fixture_dir)
        .join(SCREEN_DIR)
        .join(format!("{name}.json")))
}

fn fixture_tree(name: &str) -> Result<TreeNode, Box<dyn Error>> {
    let source = std::fs::read_to_string(screen_path(name)?)?;
    Ok(serde_json::from_str(&source)?)
}

fn shipped_tokens() -> Result<TokenSet, Box<dyn Error>> {
    let config = UiConfig::defaults()?;
    let theme = ThemeLoader::new(&repo_root()?.join(&config.theme.directory))
        .load(&config.theme.default)?;
    Ok(theme.tokens)
}

fn configured_codes() -> Result<Vec<DiagnosticCode>, Box<dyn Error>> {
    Ok(enabled_codes(&UiConfig::defaults()?.verification))
}

fn reported_codes(name: &str) -> Result<Vec<DiagnosticCode>, Box<dyn Error>> {
    let tree = fixture_tree(name)?;
    let tokens = shipped_tokens()?;
    let enabled = configured_codes()?;
    Ok(diagnose(&tree, &tokens, &enabled)
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect())
}

#[test]
fn overlapping_controls_are_reported() -> Result<(), Box<dyn Error>> {
    assert!(reported_codes("bad_overlap")?.contains(&DiagnosticCode::Overlap));
    Ok(())
}

#[test]
fn clipped_text_is_reported() -> Result<(), Box<dyn Error>> {
    assert!(reported_codes("bad_clipped_text")?.contains(&DiagnosticCode::ClippedText));
    Ok(())
}

#[test]
fn unnamed_control_is_reported() -> Result<(), Box<dyn Error>> {
    assert!(reported_codes("bad_unnamed_control")?.contains(&DiagnosticCode::UnnamedControl));
    Ok(())
}

#[test]
fn clean_screen_has_no_diagnostics() -> Result<(), Box<dyn Error>> {
    let tree = fixture_tree("clean")?;
    let tokens = shipped_tokens()?;
    let enabled = configured_codes()?;
    let diagnostics = diagnose(&tree, &tokens, &enabled);
    assert!(
        diagnostics.is_empty(),
        "clean screen reported {diagnostics:?}"
    );
    Ok(())
}

#[test]
fn disabled_code_is_not_reported() -> Result<(), Box<dyn Error>> {
    let tree = fixture_tree("bad_overlap")?;
    let tokens = shipped_tokens()?;
    let mut enabled = configured_codes()?;
    enabled.retain(|code| *code != DiagnosticCode::Overlap);
    let reported = diagnose(&tree, &tokens, &enabled);
    assert!(
        reported.is_empty(),
        "overlap fixture reported diagnostics with overlap disabled: {reported:?}"
    );
    Ok(())
}
