//! Entry point for the Phoenix rust frontend shell.

use std::path::PathBuf;

use eframe::egui;
use ui_app::window::WindowOptions;
use ui_core::config::{LimitsConfig, UiConfig};
use ui_core::copy::CopyCatalog;
use ui_core::section::{SectionId, SectionRegistry};
use ui_core::state::{AppState, ScreenContext};
use ui_design::theme::ThemeLoader;
use ui_design::tokens::TokenSet;
use ui_sections::registry::registry;
use ui_sections::shell::app_shell;

/// Copy catalog embedded at build time from `config/copy.toml`, matching how
/// [`UiConfig::defaults`] embeds `config/ui.toml`.
const COPY: &str = include_str!("../../../config/copy.toml");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = UiConfig::defaults()?;
    config.validate()?;
    let registry = registry();
    config.validate_navigation(&registry)?;
    let repo_root = repo_root()?;
    config.validate_paths(&repo_root)?;
    let tokens = ThemeLoader::new(&repo_root.join(&config.theme.directory))
        .load(&config.theme.default)?
        .tokens;
    let copy = CopyCatalog::from_toml(COPY)?;
    let navigation = config
        .navigation
        .entries
        .iter()
        .map(|entry| SectionId::new(&entry.id))
        .collect::<Result<Vec<_>, _>>()?;
    let active = navigation
        .first()
        .cloned()
        .ok_or_else(|| std::io::Error::other("navigation must not be empty"))?;
    let state = AppState::new(active);
    let options = WindowOptions::from_config(&config);
    let title = config.window.title.clone();
    eframe::run_native(
        &title,
        options,
        Box::new(move |_creation| {
            Ok(Box::new(ShellApp {
                tokens,
                copy,
                limits: config.limits,
                state,
                navigation,
                registry,
            }))
        }),
    )?;
    Ok(())
}

/// eframe application that paints the Phoenix app shell.
struct ShellApp {
    tokens: TokenSet,
    copy: CopyCatalog,
    limits: LimitsConfig,
    state: AppState,
    navigation: Vec<SectionId>,
    registry: SectionRegistry,
}

impl eframe::App for ShellApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut ctx = ScreenContext {
            ui,
            tokens: &self.tokens,
            copy: &self.copy,
            state: &mut self.state,
            limits: &self.limits,
        };
        app_shell(&mut ctx, &self.navigation, &self.registry);
    }
}

/// Resolves the repository root once so every configured path stays
/// repository-relative.
fn repo_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other("`git rev-parse --show-toplevel` failed").into());
    }
    let text = String::from_utf8(output.stdout)?;
    Ok(PathBuf::from(text.trim()))
}
