#![forbid(unsafe_code)]
// TODO(arch-gates, QA follow-up): this crate was deleted by 70a739e and the
// baseline files by 705a221, leaving both gates.rs files under tests/ inert.
// The library and its declarative baselines are restored here and wired as
// `[[test]]` targets, so `cargo test -p phoenix-arch-tests` now really runs them.
// The recorded baselines date from the pre-cleanup tree, so a first real run
// legitimately reports drift (G7/G10/G12); re-baseline deliberately with
// `cargo run -p phoenix-arch-tests --bin phoenix-arch-gates -- --update-baselines`
// after reviewing each finding. `crates/OWNERS.toml` also lost this crate's
// declaration in the cleanup; G10 needs that entry restored outside this scope.

pub mod affected;
pub mod boundaries;
pub mod composition;
pub mod external_boundaries;
pub mod gates;
pub mod panics;
pub mod registration;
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

#[must_use]
pub fn declarations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[must_use]
pub fn crates_dir() -> PathBuf {
    repo_root().join("crates")
}

#[must_use]
pub fn workspace_manifest() -> PathBuf {
    repo_root().join("Cargo.toml")
}
