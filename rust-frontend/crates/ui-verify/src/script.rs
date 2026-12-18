//! Declarative input scripts for the verification harness.
//!
//! A script is a JSON array of steps. Each step addresses one node by its
//! accessible label, its AccessKit role, or both:
//!
//! ```json
//! [
//!   { "step": "click", "by": { "label": "Bots" } },
//!   { "step": "type", "by": { "role": "TextInput" }, "text": "hello" },
//!   { "step": "wait" }
//! ]
//! ```

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use egui_kittest::kittest::By;
use serde::Deserialize;

use crate::harness::{AppHarness, HarnessError};

/// One locator for a node in the semantic tree.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Locator {
    /// Accessible label, matched exactly.
    #[serde(default)]
    pub label: Option<String>,
    /// AccessKit role name, matched case-insensitively (`button`, `TextInput`).
    #[serde(default)]
    pub role: Option<String>,
}

impl Locator {
    /// Whether the locator names nothing and would match too much.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.label.is_none() && self.role.is_none()
    }

    /// Builds the kittest filter for this locator.
    #[must_use]
    pub fn to_by(&self) -> By<'_> {
        let mut by = By::new();
        if let Some(label) = &self.label {
            by = by.label(label);
        }
        if let Some(role) = &self.role {
            by = by.predicate(move |node| role_matches(&format!("{:?}", node.role()), role));
        }
        by
    }
}

/// One scripted step.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum ScriptStep {
    /// Clicks the matching node.
    Click {
        /// Node to click.
        by: Locator,
    },
    /// Focuses the matching node and types text into it.
    Type {
        /// Node to type into.
        by: Locator,
        /// Text to type.
        text: String,
    },
    /// Runs the harness until the frame settles.
    Wait,
}

/// A sequence of scripted steps.
///
/// Deserialized from a JSON array; see the module documentation for the
/// shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct UiScript {
    /// Steps executed in order.
    pub steps: Vec<ScriptStep>,
}

impl UiScript {
    /// Loads a script from a JSON file.
    ///
    /// # Errors
    ///
    /// Returns [`ScriptError::Io`] when the file cannot be read and
    /// [`ScriptError::Parse`] when it is not valid script JSON.
    pub fn load(path: &Path) -> Result<Self, ScriptError> {
        let source = std::fs::read_to_string(path).map_err(|source| ScriptError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json(&source)
    }

    /// Parses a script from a JSON string.
    ///
    /// # Errors
    ///
    /// Returns [`ScriptError::Parse`] when `source` is not valid script JSON.
    pub fn from_json(source: &str) -> Result<Self, ScriptError> {
        serde_json::from_str(source).map_err(|source| ScriptError::Parse { source })
    }
}

/// Runs every step of `script` in order against `harness`.
///
/// # Errors
///
/// Returns [`ScriptError::EmptyLocator`] when a step names no node, and
/// [`ScriptError::Harness`] when a step's harness action fails.
pub fn run_script(script: &UiScript, harness: &mut AppHarness) -> Result<(), ScriptError> {
    for (index, step) in script.steps.iter().enumerate() {
        let step_number = index + 1;
        match step {
            ScriptStep::Click { by } => {
                let by = by_for(by, step_number)?;
                harness.click(by).map_err(|source| ScriptError::Harness {
                    step: step_number,
                    source: Box::new(source),
                })?;
            }
            ScriptStep::Type { by, text } => {
                let by = by_for(by, step_number)?;
                harness
                    .type_text(by, text)
                    .map_err(|source| ScriptError::Harness {
                        step: step_number,
                        source: Box::new(source),
                    })?;
            }
            ScriptStep::Wait => {
                let summary = harness.run();
                if !summary.settled() {
                    return Err(ScriptError::Unsettled { step: step_number });
                }
            }
        }
    }
    Ok(())
}

/// Builds a filter, rejecting locators that name nothing.
fn by_for(target: &Locator, step: usize) -> Result<By<'_>, ScriptError> {
    if target.is_empty() {
        return Err(ScriptError::EmptyLocator { step });
    }
    Ok(target.to_by())
}

/// Whether an AccessKit role name matches a requested role.
///
/// Matching ignores case, underscores and hyphens, so `text_input`,
/// `TextInput` and `textinput` are the same role.
fn role_matches(node_role: &str, requested: &str) -> bool {
    normalize_role(node_role) == normalize_role(requested)
}

/// Keeps only lowercase alphanumerics of a role name.
fn normalize_role(role: &str) -> String {
    role.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

/// Errors produced while loading or running a script.
#[derive(Debug)]
pub enum ScriptError {
    /// The script file could not be read.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// The script is not valid JSON for the step schema.
    Parse {
        /// Underlying JSON error.
        source: serde_json::Error,
    },
    /// A step has neither a label nor a role.
    EmptyLocator {
        /// One-based step number.
        step: usize,
    },
    /// The UI did not settle during a wait step.
    Unsettled {
        /// One-based step number.
        step: usize,
    },
    /// A harness action failed.
    Harness {
        /// One-based step number.
        step: usize,
        /// Underlying harness error.
        source: Box<HarnessError>,
    },
}

impl fmt::Display for ScriptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(
                    formatter,
                    "failed to read script `{}`: {source}",
                    path.display()
                )
            }
            Self::Parse { source } => write!(formatter, "invalid script: {source}"),
            Self::EmptyLocator { step } => {
                write!(formatter, "script step {step} needs a label or a role")
            }
            Self::Unsettled { step } => {
                write!(formatter, "script step {step} did not settle")
            }
            Self::Harness { step, source } => {
                write!(formatter, "script step {step} failed: {source}")
            }
        }
    }
}

impl Error for ScriptError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse { source } => Some(source),
            Self::Harness { source, .. } => Some(source.as_ref()),
            Self::EmptyLocator { .. } | Self::Unsettled { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Locator, ScriptStep, UiScript, role_matches};

    #[test]
    fn parses_steps_from_a_json_array() -> Result<(), Box<dyn std::error::Error>> {
        let script = UiScript::from_json(
            r#"[{"step":"click","by":{"label":"Send"}},{"step":"type","by":{"role":"text_input"},"text":"hi"},{"step":"wait"}]"#,
        )?;
        assert_eq!(script.steps.len(), 3);
        assert_eq!(
            script.steps.first(),
            Some(&ScriptStep::Click {
                by: Locator {
                    label: Some("Send".to_owned()),
                    role: None,
                },
            })
        );
        assert_eq!(script.steps.last(), Some(&ScriptStep::Wait));
        Ok(())
    }

    #[test]
    fn locator_without_label_or_role_is_empty() {
        assert!(
            Locator {
                label: None,
                role: None
            }
            .is_empty()
        );
        assert!(
            !Locator {
                label: Some("Send".to_owned()),
                role: None
            }
            .is_empty()
        );
    }

    #[test]
    fn role_matching_ignores_case_and_separators() {
        assert!(role_matches("TextInput", "text_input"));
        assert!(role_matches("Button", "button"));
        assert!(!role_matches("Button", "Tab"));
    }
}
