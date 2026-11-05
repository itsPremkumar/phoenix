//! Phoenix Filesystem Plugin (`phoenix.filesystem`).
#![allow(dead_code)]
//!
//! Provides path-jailed file inspection, modification, directory listing,
//! and recursive search capabilities as a standalone, reusable plugin.

pub mod search;
pub mod utility;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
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
            max_file_size_bytes: 10 * 1024 * 1024, // 10MB
        }
    }
}

pub struct FilesystemPlugin {
    manifest: PluginManifest,
    config: FilesystemConfig,
}

impl FilesystemPlugin {
    pub const ID: &'static str = "phoenix.filesystem";

    pub fn new(config: FilesystemConfig) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "filesystem"));
        manifest.capabilities.extend([
            "filesystem.read".into(),
            "filesystem.write".into(),
            "filesystem.list".into(),
            "filesystem.search".into(),
            "filesystem.patch".into(),
        ]);
        manifest
            .requested_permissions
            .insert("filesystem.access".into());
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest, config }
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

    /// Validates whether a requested path is inside the allowed workspace roots.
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

#[async_trait]
impl PhoenixPlugin for FilesystemPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(
            plugin = Self::ID,
            read_only = self.config.read_only,
            roots = ?self.config.roots,
            "Filesystem plugin activated"
        );
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Filesystem plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        for root in &self.config.roots {
            if !root.exists() {
                return Err(format!("Root directory does not exist: {}", root.display()));
            }
        }
        Ok(())
    }
}
