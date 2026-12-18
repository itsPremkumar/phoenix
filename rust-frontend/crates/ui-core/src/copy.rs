//! User-visible copy loaded from `config/copy.toml`.
//!
//! Nested TOML tables are flattened to dotted keys, so a document such as
//! `[chat] send = "Send"` is read as `chat.send`.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Source label used when the catalog does not come from a file.
const INLINE_SOURCE: &str = "<inline>";

/// A copy catalog flattened to dotted keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyCatalog {
    entries: BTreeMap<String, String>,
}

/// Errors produced while reading, parsing or looking up copy.
#[derive(Debug)]
pub enum CopyError {
    /// The catalog file could not be read.
    Read {
        /// Path that could not be read.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// The catalog is not valid TOML or contains a non-text value.
    Parse {
        /// Path of the parsed source.
        path: PathBuf,
        /// Underlying TOML error.
        source: toml::de::Error,
    },
    /// No copy is defined for the key.
    Missing {
        /// Dotted key that was requested.
        key: String,
    },
}

impl CopyCatalog {
    /// Loads the catalog from the TOML file at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`CopyError::Read`] when the file cannot be read, and
    /// [`CopyError::Parse`] when its contents are invalid.
    pub fn load(path: &Path) -> Result<Self, CopyError> {
        let source = std::fs::read_to_string(path).map_err(|error| CopyError::Read {
            path: path.to_path_buf(),
            source: error,
        })?;
        Self::parse(&source, path)
    }

    /// Parses a catalog from a TOML string.
    ///
    /// # Errors
    ///
    /// Returns [`CopyError::Parse`] when `source` is not valid TOML or a value
    /// is not a string.
    pub fn from_toml(source: &str) -> Result<Self, CopyError> {
        Self::parse(source, Path::new(INLINE_SOURCE))
    }

    /// Looks up the copy for a dotted key.
    ///
    /// # Errors
    ///
    /// Returns [`CopyError::Missing`] naming the key when it is not defined.
    pub fn get(&self, key: &str) -> Result<&str, CopyError> {
        self.entries
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| CopyError::Missing {
                key: key.to_owned(),
            })
    }

    /// Iterates over every dotted key and its copy, in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    fn parse(source: &str, path: &Path) -> Result<Self, CopyError> {
        let document: BTreeMap<String, toml::Value> =
            toml::from_str(source).map_err(|error| CopyError::Parse {
                path: path.to_path_buf(),
                source: error,
            })?;
        let mut entries = BTreeMap::new();
        for (key, value) in document {
            flatten(value, &key, &mut entries).map_err(|error| CopyError::Parse {
                path: path.to_path_buf(),
                source: error,
            })?;
        }
        Ok(Self { entries })
    }
}

/// Flattens one TOML value into `entries`, rejecting anything but text.
fn flatten(
    value: toml::Value,
    prefix: &str,
    entries: &mut BTreeMap<String, String>,
) -> Result<(), toml::de::Error> {
    match value {
        toml::Value::Table(table) => {
            for (key, child) in table {
                flatten(child, &format!("{prefix}.{key}"), entries)?;
            }
            Ok(())
        }
        other => {
            let text = String::deserialize(other).map_err(|error| {
                <toml::de::Error as serde::de::Error>::custom(format!(
                    "copy `{prefix}` must be a string: {error}"
                ))
            })?;
            entries.insert(prefix.to_owned(), text);
            Ok(())
        }
    }
}

impl fmt::Display for CopyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(
                    formatter,
                    "failed to read copy catalog `{}`: {source}",
                    path.display()
                )
            }
            Self::Parse { path, source } => {
                write!(
                    formatter,
                    "failed to parse copy catalog `{}`: {source}",
                    path.display()
                )
            }
            Self::Missing { key } => write!(formatter, "missing copy key `{key}`"),
        }
    }
}

impl Error for CopyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::Missing { .. } => None,
        }
    }
}
