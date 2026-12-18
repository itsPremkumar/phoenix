//! Theme files and the loader that resolves them by name.

use std::path::{Path, PathBuf};

use crate::tokens::{TokenError, TokenSet};

/// One named theme and its tokens.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Theme name, as declared by the theme file.
    pub name: String,
    /// Design tokens for the theme.
    pub tokens: TokenSet,
}

/// Loads theme files from one directory.
#[derive(Debug, Clone)]
pub struct ThemeLoader {
    directory: PathBuf,
}

impl ThemeLoader {
    /// Creates a loader rooted at `directory`.
    #[must_use]
    pub fn new(directory: &Path) -> Self {
        Self {
            directory: directory.to_path_buf(),
        }
    }

    /// Loads, validates and names the theme called `name`.
    ///
    /// # Errors
    ///
    /// Returns [`TokenError::Read`] when `<name>.toml` cannot be read, and the
    /// same errors as [`TokenSet::load`] and [`TokenSet::validate`] when it is
    /// invalid.
    pub fn load(&self, name: &str) -> Result<Theme, TokenError> {
        let path = self.directory.join(format!("{name}.toml"));
        let tokens = TokenSet::load(&path)?;
        tokens.validate()?;
        Ok(Theme {
            name: tokens.name.clone(),
            tokens,
        })
    }
}
