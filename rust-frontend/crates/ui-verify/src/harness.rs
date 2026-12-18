//! Headless harness around the Phoenix app shell.
//!
//! [`AppHarness`] wraps [`egui_kittest::Harness`] and drives the real shell
//! (`ui_sections::shell::app_shell`) with the shipped configuration, tokens
//! and copy. Every test from this task onward goes through it; the raw
//! `egui_kittest` harness stays reserved for single-widget tests.

use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use egui::{ColorImage, Rect, Theme, Vec2, pos2};
use egui_kittest::kittest::{AccessKitNode, By, Queryable, State};
use egui_kittest::{Harness, Node};
use serde::{Deserialize, Serialize};
use ui_core::config::{ConfigError, UiConfig};
use ui_core::copy::{CopyCatalog, CopyError};
use ui_core::section::{SectionId, SectionIdError, SectionRegistry};
use ui_core::state::{AppState, ScreenContext};
use ui_design::theme::ThemeLoader;
use ui_design::tokens::{TokenError, TokenSet};
use ui_sections::registry::registry;
use ui_sections::shell::app_shell;

use crate::diagnostics::{Diagnostic, DiagnosticCode, diagnose};

/// `pixels_per_point` used by the harness.
///
/// A fixed scale keeps AccessKit rects (physical pixels) equal to logical
/// points, so diagnostics and snapshots are comparable across hosts.
const PIXELS_PER_POINT: f32 = 1.0;

/// Summary of one harness run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSummary {
    /// Frames run to settle, or `None` when the UI kept repainting past the
    /// harness step budget.
    pub steps: Option<u64>,
}

impl FrameSummary {
    /// Whether the frame settled within the step budget.
    #[must_use]
    pub const fn settled(&self) -> bool {
        self.steps.is_some()
    }
}

/// Semantic node of the AccessKit tree, detached from the harness.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    /// Stable AccessKit node id.
    pub id: String,
    /// AccessKit role name, such as `Button` or `Label`.
    pub role: String,
    /// Accessible name, when the node exposes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Accessible value, when the node exposes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Bounding rect in AccessKit pixels.
    pub rect: Rect,
    /// Child nodes in AccessKit order.
    #[serde(default)]
    pub children: Vec<Self>,
}

impl TreeNode {
    /// Captures the current AccessKit tree of `state`.
    #[must_use]
    pub fn from_state(state: &State) -> Self {
        Self::from_accesskit_node(state.root())
    }

    /// Recursively converts one AccessKit node and its descendants.
    fn from_accesskit_node(node: AccessKitNode<'_>) -> Self {
        let rect = node.bounding_box().map_or(Rect::ZERO, |rect| {
            Rect::from_min_max(
                pos2(coordinate(rect.x0), coordinate(rect.y0)),
                pos2(coordinate(rect.x1), coordinate(rect.y1)),
            )
        });
        Self {
            id: node.locate().0.0.to_string(),
            role: format!("{:?}", node.role()),
            label: node.label(),
            value: node.value(),
            rect,
            children: node.children().map(Self::from_accesskit_node).collect(),
        }
    }
}

/// Converts an AccessKit coordinate from `f64` to `f32`.
///
/// Out-of-range values saturate instead of silently wrapping; the string
/// round-trip is used because Rust has no lossless `f64` to `f32` conversion.
fn coordinate(value: f64) -> f32 {
    value
        .to_string()
        .parse::<f32>()
        .unwrap_or(if value.is_sign_negative() {
            f32::MIN
        } else {
            f32::MAX
        })
}

/// State the shell closure borrows each frame.
struct ShellState {
    config: UiConfig,
    tokens: TokenSet,
    copy: CopyCatalog,
    state: AppState,
    navigation: Vec<SectionId>,
    registry: SectionRegistry,
}

/// Draws the app shell for the harness.
fn draw_shell(ui: &mut egui::Ui, shell: &mut ShellState) {
    let mut context = ScreenContext {
        ui,
        tokens: &shell.tokens,
        copy: &shell.copy,
        state: &mut shell.state,
        limits: &shell.config.limits,
    };
    app_shell(&mut context, &shell.navigation, &shell.registry);
}

/// Drives the app shell headlessly.
pub struct AppHarness {
    harness: Harness<'static, ShellState>,
}

impl AppHarness {
    /// Builds the harness from configuration and design inputs.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::Config`] when the navigation entries do not
    /// match the registered sections.
    pub fn from_parts(
        config: &UiConfig,
        tokens: &TokenSet,
        copy: &CopyCatalog,
        state: AppState,
    ) -> Result<Self, HarnessError> {
        let registry = registry();
        config
            .validate_navigation(&registry)
            .map_err(|source| HarnessError::Config { source })?;
        let navigation = config
            .navigation
            .entries
            .iter()
            .map(|entry| SectionId::new(&entry.id))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| HarnessError::Section { source })?;
        let shell = ShellState {
            config: config.clone(),
            tokens: tokens.clone(),
            copy: copy.clone(),
            state,
            navigation,
            registry,
        };
        let harness = Harness::builder()
            .with_size(window_size(config))
            .with_pixels_per_point(PIXELS_PER_POINT)
            .with_theme(egui_theme(&config.theme.default))
            .build_ui_state(draw_shell, shell);
        Ok(Self { harness })
    }

    /// Loads configuration, theme, copy and initial state, then builds the
    /// harness.
    ///
    /// `config_path` is a `ui.toml`-shaped file; the copy catalog is read from
    /// `copy.toml` next to it, and theme paths are resolved from the repository
    /// root.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the repository root cannot be resolved,
    /// the configuration, theme or copy cannot be loaded or validated, the
    /// navigation list is empty, or a navigation id is not kebab-case.
    pub fn from_config(config_path: &Path) -> Result<Self, HarnessError> {
        let repository_root = repo_root()?;
        let config =
            UiConfig::load(config_path).map_err(|source| HarnessError::Config { source })?;
        config
            .validate()
            .map_err(|source| HarnessError::Config { source })?;
        config
            .validate_paths(&repository_root)
            .map_err(|source| HarnessError::Config { source })?;
        let tokens = ThemeLoader::new(&repository_root.join(&config.theme.directory))
            .load(&config.theme.default)
            .map_err(|source| HarnessError::Tokens { source })?
            .tokens;
        let copy = CopyCatalog::load(&config_path.with_file_name("copy.toml"))
            .map_err(|source| HarnessError::Copy { source })?;
        let first = config
            .navigation
            .entries
            .first()
            .ok_or(HarnessError::EmptyNavigation)?;
        let state = AppState::new(
            SectionId::new(&first.id).map_err(|source| HarnessError::Section { source })?,
        );
        Self::from_parts(&config, &tokens, &copy, state)
    }

    /// Runs the shell until it settles, reporting whether it did.
    pub fn run(&mut self) -> FrameSummary {
        FrameSummary {
            steps: self.harness.run_ok(),
        }
    }

    /// Runs the shell, turning an unsettled frame into an error.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::Run`] when the UI does not settle within the
    /// harness step budget.
    pub fn run_settled(&mut self) -> Result<FrameSummary, HarnessError> {
        let steps = self.harness.try_run().map_err(|error| HarnessError::Run {
            message: error.to_string(),
        })?;
        Ok(FrameSummary { steps: Some(steps) })
    }

    /// Clicks the single node matching `by`, then runs to settle.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::NodeNotFound`] when no node matches, and the
    /// same errors as [`Self::run_settled`].
    pub fn click(&mut self, by: By<'_>) -> Result<(), HarnessError> {
        {
            let node = self.query(by)?;
            node.click();
        }
        self.run_settled()?;
        Ok(())
    }

    /// Focuses the node matching `by`, types `text` into it, then settles.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::NodeNotFound`] when no node matches, and the
    /// same errors as [`Self::run_settled`].
    pub fn type_text(&mut self, by: By<'_>, text: &str) -> Result<(), HarnessError> {
        {
            let node = self.query(by.clone())?;
            node.focus();
        }
        self.run_settled()?;
        {
            let node = self.query(by)?;
            node.type_text(text);
        }
        self.run_settled()?;
        Ok(())
    }

    /// Captures the current semantic tree.
    #[must_use]
    pub fn tree(&self) -> TreeNode {
        TreeNode::from_state(self.harness.kittest_state())
    }

    /// Runs the enabled diagnostics over the current tree.
    #[must_use]
    pub fn diagnostics(&self, tokens: &TokenSet, enabled: &[DiagnosticCode]) -> Vec<Diagnostic> {
        diagnose(&self.tree(), tokens, enabled)
    }

    /// Renders the last frame as an unmultiplied color image.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::Render`] when the renderer cannot produce an
    /// image.
    pub fn image(&mut self) -> Result<ColorImage, HarnessError> {
        let rendered = self
            .harness
            .render()
            .map_err(|message| HarnessError::Render { message })?;
        Ok(color_image(&rendered))
    }

    /// The configuration the harness was built from.
    #[must_use]
    pub fn config(&self) -> &UiConfig {
        &self.harness.state().config
    }

    /// The design tokens the shell draws with.
    #[must_use]
    pub fn tokens(&self) -> &TokenSet {
        &self.harness.state().tokens
    }

    /// Finds the single node matching `by`.
    ///
    /// kittest's own `query` panics when a locator is ambiguous, so matches are
    /// counted here instead.
    fn query<'a>(&'a self, by: By<'a>) -> Result<Node<'a>, HarnessError> {
        let query = format!("{by:?}");
        let mut matches = self.harness.query_all(by);
        let first = matches.next();
        let second = matches.next();
        match (first, second) {
            (Some(node), None) => Ok(node),
            (None, _) => Err(HarnessError::NodeNotFound { query }),
            (Some(_), Some(_)) => Err(HarnessError::NodeAmbiguous { query }),
        }
    }
}

/// Converts a rendered RGBA buffer into an egui image.
fn color_image(image: &image::RgbaImage) -> ColorImage {
    let width = usize::try_from(image.width()).unwrap_or(usize::MAX);
    let height = usize::try_from(image.height()).unwrap_or(usize::MAX);
    ColorImage::from_rgba_unmultiplied([width, height], image.as_raw())
}

/// Configured window size in logical points.
fn window_size(config: &UiConfig) -> Vec2 {
    Vec2::new(
        logical_points(config.window.width),
        logical_points(config.window.height),
    )
}

/// Converts a configured pixel dimension to logical points.
///
/// `f32` represents every `u16` exactly, so dimensions above that clamp
/// instead of being rounded by a lossy cast.
fn logical_points(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

/// Maps the configured theme name to the egui widget theme.
fn egui_theme(name: &str) -> Theme {
    if name.contains("light") {
        Theme::Light
    } else {
        Theme::Dark
    }
}

/// Resolves the repository root with git.
///
/// # Errors
///
/// Returns [`HarnessError::RepoRoot`] when git cannot be executed, fails, or
/// prints a non-UTF-8 path.
pub fn repo_root() -> Result<PathBuf, HarnessError> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|error| HarnessError::RepoRoot {
            message: error.to_string(),
        })?;
    if !output.status.success() {
        return Err(HarnessError::RepoRoot {
            message: "`git rev-parse --show-toplevel` failed".to_owned(),
        });
    }
    let text = String::from_utf8(output.stdout).map_err(|error| HarnessError::RepoRoot {
        message: error.to_string(),
    })?;
    Ok(PathBuf::from(text.trim()))
}

/// Errors produced while building or driving the harness.
#[derive(Debug)]
pub enum HarnessError {
    /// The UI configuration could not be loaded or validated.
    Config {
        /// Underlying configuration error.
        source: ConfigError,
    },
    /// The theme tokens could not be loaded.
    Tokens {
        /// Underlying token error.
        source: TokenError,
    },
    /// The copy catalog could not be loaded.
    Copy {
        /// Underlying copy error.
        source: CopyError,
    },
    /// A navigation id is not valid kebab-case.
    Section {
        /// Underlying section id error.
        source: SectionIdError,
    },
    /// The configuration has no navigation entries.
    EmptyNavigation,
    /// The repository root could not be resolved.
    RepoRoot {
        /// Why resolution failed.
        message: String,
    },
    /// The shell did not settle within the harness step budget.
    Run {
        /// Renderer-independent description of the unsettled frame.
        message: String,
    },
    /// No node matched a locator.
    NodeNotFound {
        /// Debug form of the locator.
        query: String,
    },
    /// More than one node matched a locator.
    NodeAmbiguous {
        /// Debug form of the locator.
        query: String,
    },
    /// The frame could not be rendered.
    Render {
        /// Renderer error.
        message: String,
    },
}

impl fmt::Display for HarnessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config { source } => write!(formatter, "invalid ui configuration: {source}"),
            Self::Tokens { source } => write!(formatter, "invalid theme tokens: {source}"),
            Self::Copy { source } => write!(formatter, "invalid copy catalog: {source}"),
            Self::Section { source } => write!(formatter, "invalid section id: {source}"),
            Self::EmptyNavigation => formatter.write_str("navigation must not be empty"),
            Self::RepoRoot { message } => {
                write!(formatter, "could not resolve repository root: {message}")
            }
            Self::Run { message } => write!(formatter, "ui did not settle: {message}"),
            Self::NodeNotFound { query } => write!(formatter, "no node matched {query}"),
            Self::NodeAmbiguous { query } => {
                write!(formatter, "more than one node matched {query}")
            }
            Self::Render { message } => write!(formatter, "could not render frame: {message}"),
        }
    }
}

impl Error for HarnessError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Config { source } => Some(source),
            Self::Tokens { source } => Some(source),
            Self::Copy { source } => Some(source),
            Self::Section { source } => Some(source),
            Self::EmptyNavigation
            | Self::RepoRoot { .. }
            | Self::Run { .. }
            | Self::NodeNotFound { .. }
            | Self::NodeAmbiguous { .. }
            | Self::Render { .. } => None,
        }
    }
}
