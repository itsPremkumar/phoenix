//! Diagnostics tests driven by recorded semantic trees.
//!
//! Fixtures are plain JSON trees under `rust-frontend/tests/fixtures/screens`,
//! so these tests do not need a GPU or a running app.

use std::error::Error;
use std::path::Path;

use ui_core::config::UiConfig;
use ui_design::tokens::TokenSet;
use ui_verify::diagnostics::{DiagnosticCode, diagnose, enabled_codes};
use ui_verify::harness::TreeNode;

/// Fixtures live in the workspace tree, not in this crate.
const FIXTURE_DIR: &str = "../../tests/fixtures/screens";
/// Theme used for contrast checks in these tests.
const THEME_PATH: &str = "../../config/themes/phoenix-dark.toml";

fn fixture_tree(name: &str) -> Result<TreeNode, Box<dyn Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(FIXTURE_DIR)
        .join(format!("{name}.json"));
    let source = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&source)?)
}

fn shipped_tokens() -> Result<TokenSet, Box<dyn Error>> {
    let tokens = TokenSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join(THEME_PATH))?;
    tokens.validate()?;
    Ok(tokens)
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
