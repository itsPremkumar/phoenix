pub mod affected;
pub mod boundaries;
pub mod composition;
pub mod gates;
pub mod panics;
pub mod sources;

use std::path::{Path, PathBuf};

pub fn repo_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for ancestor in manifest.ancestors() {
        if ancestor.join("Cargo.toml").is_file() && ancestor.join("crates").is_dir() {
            return ancestor.to_path_buf();
        }
    }
    manifest
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(manifest)
}

pub fn declarations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn crates_dir() -> PathBuf {
    repo_root().join("crates")
}

pub fn workspace_manifest() -> PathBuf {
    repo_root().join("Cargo.toml")
}
