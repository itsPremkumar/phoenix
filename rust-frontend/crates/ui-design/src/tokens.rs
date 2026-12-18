//! Design tokens parsed from a theme TOML file.
//!
//! Every color, spacing, radius, type and motion value the rust frontend draws
//! with comes from a [`TokenSet`]; nothing is hardcoded in widgets.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Source label used when tokens do not come from a file.
const INLINE_SOURCE: &str = "<inline>";

/// Keys every theme document must define before the schema is applied.
const REQUIRED_KEYS: [&str; 6] = ["name", "color", "spacing", "radius", "typography", "motion"];

/// Every design token for one theme.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenSet {
    /// Theme name; it must match the file stem used by
    /// [`crate::theme::ThemeLoader`].
    pub name: String,
    /// Color roles for surfaces, text and states.
    pub color: ColorTokens,
    /// Spacing steps in logical pixels.
    pub spacing: SpacingScale,
    /// Corner radii in logical pixels.
    pub radius: RadiusScale,
    /// Named text styles.
    pub typography: TypeScale,
    /// Motion durations and spring settings.
    pub motion: MotionTokens,
}

/// An opaque 8-bit RGB color, written as `#rrggbb` in theme files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// Parses a `#rrggbb` color, returning `None` for any other shape.
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 {
            return None;
        }
        let mut channels = [0_u8; 3];
        for (index, channel) in channels.iter_mut().enumerate() {
            let start = index * 2;
            let pair = digits.get(start..start + 2)?;
            *channel = u8::from_str_radix(pair, 16).ok()?;
        }
        let [r, g, b] = channels;
        Some(Self { r, g, b })
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Self::from_hex(&text).ok_or_else(|| {
            <D::Error as serde::de::Error>::custom(format!(
                "expected a `#rrggbb` color, found `{text}`"
            ))
        })
    }
}

/// Color roles for every surface and semantic state.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorTokens {
    /// Page background.
    pub surface: Rgb,
    /// Raised card surface.
    pub surface_raised: Rgb,
    /// Overlay surface for popovers and modals.
    pub surface_overlay: Rgb,
    /// Primary text.
    pub text_primary: Rgb,
    /// Secondary text.
    pub text_muted: Rgb,
    /// Text for disabled controls.
    pub text_disabled: Rgb,
    /// Primary action color.
    pub accent: Rgb,
    /// Text drawn on [`ColorTokens::accent`].
    pub accent_text: Rgb,
    /// Destructive and error state color.
    pub danger: Rgb,
    /// Success state color.
    pub success: Rgb,
    /// Warning and attention state color.
    pub warning: Rgb,
    /// Divider and outline color.
    pub border: Rgb,
    /// Keyboard focus ring color.
    pub focus_ring: Rgb,
}

/// Spacing steps in logical pixels, from tightest to loosest.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpacingScale {
    /// Extra-small step.
    pub xs: f32,
    /// Small step.
    pub sm: f32,
    /// Medium step.
    pub md: f32,
    /// Large step.
    pub lg: f32,
    /// Extra-large step.
    pub xl: f32,
}

/// Corner radii in logical pixels.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RadiusScale {
    /// Small radius.
    pub sm: f32,
    /// Medium radius.
    pub md: f32,
    /// Large radius.
    pub lg: f32,
}

/// Named text styles.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeScale {
    /// Default body text.
    pub body: TextStyle,
    /// Section and page titles.
    pub title: TextStyle,
}

/// One text style.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextStyle {
    /// Font family name.
    pub family: String,
    /// Font size in logical pixels.
    pub size: f32,
    /// Line height in logical pixels.
    pub line_height: f32,
    /// Font weight, from 1 to 1000.
    pub weight: u16,
}

/// Motion durations and spring settings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionTokens {
    /// Duration of quick feedback in milliseconds.
    pub fast_ms: u64,
    /// Duration of standard transitions in milliseconds.
    pub normal_ms: u64,
    /// Duration of spring-driven movement in milliseconds.
    pub spring_duration_ms: u64,
    /// Spring bounce factor, from 0 to 1.
    pub spring_bounce: f32,
}

/// Errors produced while reading, parsing or validating theme tokens.
#[derive(Debug)]
pub enum TokenError {
    /// A theme file could not be read.
    Read {
        /// Path that could not be read.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// A theme document is not valid TOML for the token schema.
    Parse {
        /// Path of the parsed document.
        path: PathBuf,
        /// Underlying TOML error.
        source: toml::de::Error,
    },
    /// A required token or section is absent.
    Missing {
        /// Dotted token path.
        path: String,
    },
    /// A token value is out of range.
    Invalid {
        /// Dotted token path.
        path: String,
        /// Why the token is invalid.
        message: String,
    },
}

impl TokenSet {
    /// Parses a token set from a TOML string.
    ///
    /// # Errors
    ///
    /// Returns [`TokenError::Missing`] when a required section is absent, and
    /// [`TokenError::Parse`] when `source` is not valid TOML or does not match
    /// the token schema.
    pub fn from_toml(source: &str) -> Result<Self, TokenError> {
        Self::parse(source, Path::new(INLINE_SOURCE))
    }

    /// Loads a token set from the theme file at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`TokenError::Read`] when the file cannot be read, and the same
    /// errors as [`TokenSet::from_toml`] when its contents are invalid.
    pub fn load(path: &Path) -> Result<Self, TokenError> {
        let source = std::fs::read_to_string(path).map_err(|error| TokenError::Read {
            path: path.to_path_buf(),
            source: error,
        })?;
        Self::parse(&source, path)
    }

    /// Checks numeric ranges and required text.
    ///
    /// # Errors
    ///
    /// Returns [`TokenError::Invalid`] naming the first token that is out of
    /// range: spacing and radius must be finite and non-negative, text sizes
    /// and line heights must be finite and positive, font families and the
    /// theme name must not be empty, font weights must be 1 to 1000, and the
    /// spring bounce must lie between 0 and 1.
    pub fn validate(&self) -> Result<(), TokenError> {
        require_non_empty("name", &self.name)?;
        self.spacing.validate()?;
        self.radius.validate()?;
        self.typography.validate()?;
        self.motion.validate()
    }

    fn parse(source: &str, path: &Path) -> Result<Self, TokenError> {
        let document: toml::Value = toml::from_str(source).map_err(|error| TokenError::Parse {
            path: path.to_path_buf(),
            source: error,
        })?;
        for key in REQUIRED_KEYS {
            if document.get(key).is_none() {
                return Err(TokenError::Missing {
                    path: key.to_owned(),
                });
            }
        }
        Self::deserialize(document).map_err(|error| TokenError::Parse {
            path: path.to_path_buf(),
            source: error,
        })
    }
}

impl SpacingScale {
    fn validate(&self) -> Result<(), TokenError> {
        for (path, value) in [
            ("spacing.xs", self.xs),
            ("spacing.sm", self.sm),
            ("spacing.md", self.md),
            ("spacing.lg", self.lg),
            ("spacing.xl", self.xl),
        ] {
            require_finite_non_negative(path, value)?;
        }
        Ok(())
    }
}

impl RadiusScale {
    fn validate(&self) -> Result<(), TokenError> {
        for (path, value) in [
            ("radius.sm", self.sm),
            ("radius.md", self.md),
            ("radius.lg", self.lg),
        ] {
            require_finite_non_negative(path, value)?;
        }
        Ok(())
    }
}

impl TypeScale {
    fn validate(&self) -> Result<(), TokenError> {
        self.body.validate("typography.body")?;
        self.title.validate("typography.title")
    }
}

impl TextStyle {
    fn validate(&self, path: &str) -> Result<(), TokenError> {
        require_non_empty(&format!("{path}.family"), &self.family)?;
        require_positive(&format!("{path}.size"), self.size)?;
        require_positive(&format!("{path}.line_height"), self.line_height)?;
        if self.weight == 0 || self.weight > 1000 {
            return Err(TokenError::Invalid {
                path: format!("{path}.weight"),
                message: format!("must be between 1 and 1000, found {}", self.weight),
            });
        }
        Ok(())
    }
}

impl MotionTokens {
    fn validate(&self) -> Result<(), TokenError> {
        if !(0.0..=1.0).contains(&self.spring_bounce) {
            return Err(TokenError::Invalid {
                path: "motion.spring_bounce".to_owned(),
                message: format!("must be between 0 and 1, found {}", self.spring_bounce),
            });
        }
        Ok(())
    }
}

fn require_non_empty(path: &str, value: &str) -> Result<(), TokenError> {
    if value.trim().is_empty() {
        return Err(TokenError::Invalid {
            path: path.to_owned(),
            message: "must not be empty".to_owned(),
        });
    }
    Ok(())
}

fn require_finite_non_negative(path: &str, value: f32) -> Result<(), TokenError> {
    if !value.is_finite() || value < 0.0 {
        return Err(TokenError::Invalid {
            path: path.to_owned(),
            message: format!("must be finite and non-negative, found {value}"),
        });
    }
    Ok(())
}

fn require_positive(path: &str, value: f32) -> Result<(), TokenError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(TokenError::Invalid {
            path: path.to_owned(),
            message: format!("must be finite and positive, found {value}"),
        });
    }
    Ok(())
}

impl fmt::Display for TokenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(
                    formatter,
                    "failed to read theme `{}`: {source}",
                    path.display()
                )
            }
            Self::Parse { path, source } => {
                write!(
                    formatter,
                    "failed to parse theme `{}`: {source}",
                    path.display()
                )
            }
            Self::Missing { path } => write!(formatter, "missing theme token `{path}`"),
            Self::Invalid { path, message } => {
                write!(formatter, "invalid theme token `{path}`: {message}")
            }
        }
    }
}

impl Error for TokenError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::Missing { .. } | Self::Invalid { .. } => None,
        }
    }
}
