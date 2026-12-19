//! Harness smoke tests against the shipped shell.
//!
//! These build the real shell through [`AppHarness`] without rendering, so
//! they need no GPU.

use std::error::Error;

use ui_core::config::UiConfig;
use ui_core::copy::CopyCatalog;
use ui_core::section::SectionId;
use ui_core::state::AppState;
use ui_design::theme::ThemeLoader;
use ui_design::tokens::TokenSet;
use ui_verify::DEFAULT_CONFIG_PATH;
use ui_verify::harness::{AppHarness, TreeNode, repo_root};

fn shipped_tokens() -> Result<TokenSet, Box<dyn Error>> {
    let config = UiConfig::defaults()?;
    let theme = ThemeLoader::new(&repo_root()?.join(&config.theme.directory))
        .load(&config.theme.default)?;
    Ok(theme.tokens)
}

fn shipped_copy() -> Result<CopyCatalog, Box<dyn Error>> {
    let path = repo_root()?
        .join(DEFAULT_CONFIG_PATH)
        .with_file_name("copy.toml");
    Ok(CopyCatalog::load(&path)?)
}

fn collect_labels(node: &TreeNode) -> Vec<String> {
    let mut labels: Vec<String> = node.label.iter().cloned().collect();
    for child in &node.children {
        labels.extend(collect_labels(child));
    }
    labels
}

#[test]
fn shipped_shell_reports_navigation_labels() -> Result<(), Box<dyn Error>> {
    let config = UiConfig::defaults()?;
    let tokens = shipped_tokens()?;
    let copy = shipped_copy()?;
    let first = config
        .navigation
        .entries
        .first()
        .ok_or("navigation is empty")?;
    let state = AppState::new(SectionId::new(&first.id)?);
    let mut harness = AppHarness::from_parts(&config, &tokens, &copy, state)?;
    let summary = harness.run();
    assert!(summary.settled(), "shell did not settle: {summary:?}");
    let labels = collect_labels(&harness.tree());
    let id = &first.id;
    let expected = copy.get(&format!("nav.{id}"))?;
    assert!(
        labels.iter().any(|label| label.as_str() == expected),
        "missing `{expected}` in {labels:?}"
    );
    Ok(())
}
