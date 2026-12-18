//! Navigation registry and app shell tests for the Phoenix rust frontend.

use std::path::{Path, PathBuf};

use egui::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_core::config::{ConfigError, NavigationEntry, UiConfig};
use ui_core::copy::{CopyCatalog, CopyError};
use ui_core::section::{SectionId, SectionIdError};
use ui_core::state::{AppState, ScreenContext};
use ui_design::theme::ThemeLoader;
use ui_design::tokens::TokenSet;
use ui_sections::registry::registry;
use ui_sections::shell::app_shell;

fn config_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn shipped_tokens() -> Result<TokenSet, Box<dyn std::error::Error>> {
    let config = UiConfig::defaults()?;
    let directory = repo_root().join(&config.theme.directory);
    Ok(ThemeLoader::new(&directory)
        .load(&config.theme.default)?
        .tokens)
}

fn shipped_copy() -> Result<CopyCatalog, CopyError> {
    CopyCatalog::load(&config_root().join("copy.toml"))
}

fn navigation(config: &UiConfig) -> Result<Vec<SectionId>, SectionIdError> {
    config
        .navigation
        .entries
        .iter()
        .map(|entry| SectionId::new(&entry.id))
        .collect()
}

fn first_section() -> Result<SectionId, Box<dyn std::error::Error>> {
    let config = UiConfig::defaults()?;
    let first = navigation(&config)?
        .into_iter()
        .next()
        .ok_or_else(|| std::io::Error::other("navigation must not be empty"))?;
    Ok(first)
}

#[test]
fn every_navigation_entry_resolves() -> Result<(), ConfigError> {
    let config = UiConfig::defaults()?;
    let registry = registry();
    config.validate_navigation(&registry)
}

#[test]
fn unknown_navigation_id_is_a_config_error() -> Result<(), ConfigError> {
    let mut config = UiConfig::defaults()?;
    config.navigation.entries.push(NavigationEntry {
        id: "does-not-exist".into(),
        label: "X".into(),
        icon: "x".into(),
    });
    assert!(matches!(
        config.validate_navigation(&registry()),
        Err(ConfigError::Validation { .. })
    ));
    Ok(())
}

#[test]
fn reordered_navigation_is_a_config_error() -> Result<(), ConfigError> {
    let mut config = UiConfig::defaults()?;
    config.navigation.entries.reverse();
    assert!(matches!(
        config.validate_navigation(&registry()),
        Err(ConfigError::Validation { .. })
    ));
    Ok(())
}

#[test]
fn registry_follows_the_navigation_order() -> Result<(), ConfigError> {
    let config = UiConfig::defaults()?;
    let registry = registry();
    let registered: Vec<&str> = registry.ids().map(SectionId::as_str).collect();
    let configured: Vec<&str> = config
        .navigation
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(registered, configured);
    Ok(())
}

#[test]
fn clicking_a_rail_item_switches_the_active_section() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = shipped_tokens()?;
    let copy = shipped_copy()?;
    let config = UiConfig::defaults()?;
    let limits = config.limits.clone();
    let registry = registry();
    let navigation = navigation(&config)?;
    let tab_count = navigation.len();
    let state = AppState::new(first_section()?);
    let placeholder = copy.get("section.placeholder")?.to_owned();
    let mut harness = Harness::new_ui_state(
        |ui, state: &mut AppState| {
            let mut ctx = ScreenContext {
                ui,
                tokens: &tokens,
                copy: &copy,
                state,
                limits: &limits,
            };
            app_shell(&mut ctx, &navigation, &registry);
        },
        state,
    );
    harness.get_by_role_and_label(Role::Tab, "Bots").click();
    harness.run();
    assert_eq!(harness.state().active_section.as_str(), "bots");
    assert_eq!(harness.get_all_by_role(Role::Tab).count(), tab_count);
    assert!(
        harness.query_by_label(&placeholder).is_some(),
        "the active section body must draw the placeholder"
    );
    Ok(())
}
