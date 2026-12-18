//! Typed configuration for the Phoenix rust frontend.

use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::section::{SectionId, SectionRegistry};

/// Configuration embedded at build time from `config/ui.toml`.
const EMBEDDED_CONFIG: &str = include_str!("../../../config/ui.toml");

/// Source label used when configuration does not come from a file.
const EMBEDDED_SOURCE: &str = "embedded";

/// Top-level configuration for the rust frontend.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiConfig {
    /// Window shell settings.
    pub window: WindowConfig,
    /// Phoenix gateway API settings.
    pub api: ApiSettings,
    /// Theme selection and location.
    pub theme: ThemeSettings,
    /// Navigation entries for the shell.
    pub navigation: NavigationConfig,
    /// UI capacity limits.
    pub limits: LimitsConfig,
    /// Verification tooling settings.
    pub verification: VerificationConfig,
    /// Paths that must never be modified.
    pub readonly: ReadonlyConfig,
}

/// Window shell settings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowConfig {
    /// Title shown in the window chrome.
    pub title: String,
    /// Initial window width in logical pixels.
    pub width: u32,
    /// Initial window height in logical pixels.
    pub height: u32,
    /// Minimum window width in logical pixels.
    pub min_width: u32,
    /// Minimum window height in logical pixels.
    pub min_height: u32,
    /// Whether the window can be resized.
    pub resizable: bool,
    /// Whether native window decorations are shown.
    pub decorations: bool,
}

/// Phoenix gateway API settings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiSettings {
    /// File describing the Phoenix endpoint, relative to the workspace root.
    pub endpoints_file: String,
    /// Timeout for a single request in milliseconds.
    pub request_timeout_ms: u64,
    /// Timeout for a streaming response in milliseconds.
    pub stream_timeout_ms: u64,
    /// Number of attempts made for a failed request.
    pub retry_attempts: u32,
    /// Delay before retrying a request in milliseconds.
    pub retry_backoff_ms: u64,
    /// User agent sent with every request.
    pub user_agent: String,
}

/// Theme selection and location.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeSettings {
    /// Name of the theme loaded at startup.
    pub default: String,
    /// Directory holding theme files, relative to the workspace root.
    pub directory: String,
}

/// Navigation entries for the shell.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavigationConfig {
    /// Ordered navigation entries.
    pub entries: Vec<NavigationEntry>,
}

/// A single navigation entry.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavigationEntry {
    /// Stable identifier used to select the entry.
    pub id: String,
    /// Text shown for the entry.
    pub label: String,
    /// Icon name shown for the entry.
    pub icon: String,
}

/// UI capacity limits.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitsConfig {
    /// Maximum number of messages rendered at once.
    pub max_visible_messages: usize,
    /// Maximum number of cached markdown renderings.
    pub markdown_cache_entries: usize,
    /// Maximum number of toasts shown at once.
    pub toast_capacity: usize,
    /// Maximum number of transcript search results shown.
    pub transcript_search_results: usize,
}

/// Verification tooling settings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationConfig {
    /// Directory for visual snapshots.
    pub snapshot_dir: String,
    /// Directory for verification scripts.
    pub script_dir: String,
    /// Directory for verification fixtures.
    pub fixture_dir: String,
    /// Diagnostic codes reported by the verifier.
    pub diagnostic_codes: Vec<String>,
    /// Port served by the verification MCP server.
    pub mcp_port: u16,
    /// Maximum fraction of differing pixels tolerated by a snapshot.
    pub snapshot_threshold: f64,
    /// Maximum number of failed pixels tolerated by a snapshot.
    pub snapshot_max_failed_pixels: u64,
    /// Settings for the hardcoded-value audit.
    pub hardcode: HardcodeConfig,
}

/// Settings for the hardcoded-value audit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HardcodeConfig {
    /// Source paths scanned by the audit.
    pub paths: Vec<String>,
    /// Patterns that must not appear in the scanned sources.
    pub patterns: Vec<String>,
    /// Paths exempt from the audit.
    pub allow: Vec<String>,
}

/// Paths that must never be modified.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadonlyConfig {
    /// Read-only paths relative to the workspace root.
    pub paths: Vec<String>,
}

/// Errors produced while reading, parsing or validating [`UiConfig`].
#[derive(Debug)]
pub enum ConfigError {
    /// The configuration source could not be read.
    Read {
        /// Path that could not be read.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// The configuration source is not valid TOML for the schema.
    Parse {
        /// Path of the parsed source.
        path: PathBuf,
        /// Underlying TOML error.
        source: toml::de::Error,
    },
    /// The configuration is structurally invalid.
    Validation {
        /// Dotted field that failed validation.
        field: String,
        /// Why the field is invalid.
        message: String,
    },
}

impl UiConfig {
    /// Parses the configuration embedded in the binary at build time.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Parse`] when the embedded TOML is not valid for
    /// the configuration schema.
    pub fn defaults() -> Result<Self, ConfigError> {
        Self::parse(EMBEDDED_CONFIG, Path::new(EMBEDDED_SOURCE))
    }

    /// Parses configuration from a TOML string.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Parse`] when `source` is not valid TOML or does
    /// not match the configuration schema.
    pub fn from_toml(source: &str) -> Result<Self, ConfigError> {
        Self::parse(source, Path::new(EMBEDDED_SOURCE))
    }

    /// Loads configuration from the file at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Read`] when the file cannot be read, and
    /// [`ConfigError::Parse`] when its contents are invalid.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let source = std::fs::read_to_string(path).map_err(|error| ConfigError::Read {
            path: path.to_path_buf(),
            source: error,
        })?;
        Self::parse(&source, path)
    }

    /// Validates the structural invariants of the configuration.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Validation`] naming the first invalid field.
    /// Non-positive timeouts, backoff values and limits, empty or duplicate
    /// navigation ids, empty read-only paths and a zero MCP port are rejected.
    pub fn validate(&self) -> Result<(), ConfigError> {
        require_positive("api.request_timeout_ms", &self.api.request_timeout_ms)?;
        require_positive("api.stream_timeout_ms", &self.api.stream_timeout_ms)?;
        require_positive("api.retry_backoff_ms", &self.api.retry_backoff_ms)?;
        require_positive(
            "limits.max_visible_messages",
            &self.limits.max_visible_messages,
        )?;
        require_positive(
            "limits.markdown_cache_entries",
            &self.limits.markdown_cache_entries,
        )?;
        require_positive("limits.toast_capacity", &self.limits.toast_capacity)?;
        require_positive(
            "limits.transcript_search_results",
            &self.limits.transcript_search_results,
        )?;
        require_positive("verification.mcp_port", &self.verification.mcp_port)?;
        self.validate_navigation_entries()?;
        self.validate_readonly()
    }

    /// Checks that the filesystem paths referenced by the configuration exist
    /// under `workspace_root`.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Validation`] naming the configuration field
    /// whose path does not exist.
    pub fn validate_paths(&self, workspace_root: &Path) -> Result<(), ConfigError> {
        let theme_directory = workspace_root.join(&self.theme.directory);
        require_exists("theme.directory", &theme_directory)?;
        let default_theme = theme_directory.join(format!("{}.toml", self.theme.default));
        require_exists("theme.default", &default_theme)
    }

    /// Checks that every navigation entry has a registered section renderer,
    /// every registered section has a navigation entry, and both lists are in
    /// the same order.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Validation`] naming the first navigation id that
    /// is not kebab-case, has no registered renderer or does not match the
    /// registered order, or the first registered section without a navigation
    /// entry.
    pub fn validate_navigation(&self, registry: &SectionRegistry) -> Result<(), ConfigError> {
        self.validate_navigation_entries()?;
        let mut registered = registry.ids();
        for (index, entry) in self.navigation.entries.iter().enumerate() {
            let id = SectionId::new(&entry.id).map_err(|error| ConfigError::Validation {
                field: format!("navigation.entries[{index}].id"),
                message: error.to_string(),
            })?;
            if registry.resolve(&id).is_none() {
                return Err(ConfigError::Validation {
                    field: format!("navigation.entries[{index}].id"),
                    message: format!("no section is registered for `{}`", entry.id),
                });
            }
            match registered.next() {
                Some(registered_id) if registered_id == &id => {}
                Some(registered_id) => {
                    return Err(ConfigError::Validation {
                        field: format!("navigation.entries[{index}].id"),
                        message: format!(
                            "`{}` is out of order; the registered order has `{registered_id}` here",
                            entry.id
                        ),
                    });
                }
                None => {
                    return Err(ConfigError::Validation {
                        field: format!("navigation.entries[{index}].id"),
                        message: format!("no registered section for `{}`", entry.id),
                    });
                }
            }
        }
        if let Some(extra) = registered.next() {
            return Err(ConfigError::Validation {
                field: "navigation.entries".to_owned(),
                message: format!("registered section `{extra}` has no navigation entry"),
            });
        }
        Ok(())
    }

    fn parse(source: &str, path: &Path) -> Result<Self, ConfigError> {
        toml::from_str(source).map_err(|error| ConfigError::Parse {
            path: path.to_path_buf(),
            source: error,
        })
    }

    fn validate_navigation_entries(&self) -> Result<(), ConfigError> {
        let mut seen: HashSet<&str> = HashSet::new();
        for (index, entry) in self.navigation.entries.iter().enumerate() {
            if entry.id.trim().is_empty() {
                return Err(ConfigError::Validation {
                    field: format!("navigation.entries[{index}].id"),
                    message: "must not be empty".to_owned(),
                });
            }
            SectionId::new(&entry.id).map_err(|error| ConfigError::Validation {
                field: format!("navigation.entries[{index}].id"),
                message: error.to_string(),
            })?;
            if !seen.insert(entry.id.as_str()) {
                let id = entry.id.as_str();
                return Err(ConfigError::Validation {
                    field: format!("navigation.entries[{index}].id"),
                    message: format!("duplicate id `{id}`"),
                });
            }
        }
        Ok(())
    }

    fn validate_readonly(&self) -> Result<(), ConfigError> {
        for (index, path) in self.readonly.paths.iter().enumerate() {
            if path.trim().is_empty() {
                return Err(ConfigError::Validation {
                    field: format!("readonly.paths[{index}]"),
                    message: "must not be empty".to_owned(),
                });
            }
        }
        Ok(())
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(formatter, "failed to read `{}`: {source}", path.display())
            }
            Self::Parse { path, source } => {
                write!(formatter, "failed to parse `{}`: {source}", path.display())
            }
            Self::Validation { field, message } => {
                write!(formatter, "invalid `{field}`: {message}")
            }
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::Validation { .. } => None,
        }
    }
}

fn require_positive<T>(field: &str, value: &T) -> Result<(), ConfigError>
where
    T: Default + PartialEq,
{
    if *value == T::default() {
        return Err(ConfigError::Validation {
            field: field.to_owned(),
            message: "must be greater than zero".to_owned(),
        });
    }
    Ok(())
}

fn require_exists(field: &str, path: &Path) -> Result<(), ConfigError> {
    if path.exists() {
        return Ok(());
    }
    let display = path.display();
    Err(ConfigError::Validation {
        field: field.to_owned(),
        message: format!("path `{display}` does not exist"),
    })
}
