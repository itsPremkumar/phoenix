#![forbid(unsafe_code)]
pub mod search;
pub mod utility;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilesystemConfig {
    pub roots: Vec<PathBuf>,
    pub read_only: bool,
    pub max_file_size_bytes: usize,
}

impl Default for FilesystemConfig {
    fn default() -> Self {
        Self {
            roots: vec![PathBuf::from(".")],
            read_only: false,
            max_file_size_bytes: 10 * 1024 * 1024,
        }
    }
}

/// A pure library helper for filesystem path scoping. The mountable
/// `FilesystemPlugin` lives in `phoenix-tools`; this shim used to advertise a
/// second, unreachable plugin with an activate() that only logged (PA-06).
pub struct FilesystemPlugin {
    config: FilesystemConfig,
}

impl FilesystemPlugin {
    pub fn new(config: FilesystemConfig) -> Self {
        Self { config }
    }

    pub fn read_only(roots: Vec<PathBuf>) -> Self {
        Self::new(FilesystemConfig {
            roots,
            read_only: true,
            ..Default::default()
        })
    }

    pub fn read_write(roots: Vec<PathBuf>) -> Self {
        Self::new(FilesystemConfig {
            roots,
            read_only: false,
            ..Default::default()
        })
    }

    pub fn config(&self) -> &FilesystemConfig {
        &self.config
    }

    pub fn is_path_allowed(&self, path: &Path) -> bool {
        let canonical = match path.canonicalize() {
            Ok(p) => p,
            Err(_) => return false,
        };
        self.config.roots.iter().any(|root| {
            if let Ok(canon_root) = root.canonicalize() {
                canonical.starts_with(canon_root)
            } else {
                false
            }
        })
    }
}

impl Default for FilesystemPlugin {
    fn default() -> Self {
        Self::new(FilesystemConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_scoping_is_config_driven() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("allowed.txt"), "ok").unwrap();
        let plugin = FilesystemPlugin::read_only(vec![directory.path().to_path_buf()]);
        assert!(plugin.is_path_allowed(&directory.path().join("allowed.txt")));
        assert!(plugin.config().read_only);
    }
}
