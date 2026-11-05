//! The engineering gates.
//!
//! Phoenix's gate is `cargo test --workspace`. These gates live inside it, so they
//! cannot be skipped by forgetting to run a script, and they fail with the same output
//! as every other test.
//!
//! Five gates:
//!
//! * [`boundaries`] — the declared dependency matrix between workspace crates.
//! * [`composition`] — a per-crate source-line budget.
//! * [`panics`] — a ratchet on panicking code in production crates.
//! * [`affected`] — the affected-area planner that decides what a change can break.
//! * [`gates`] — the architecture ratchets G2–G6: engine-dep containment, SurrealQL
//!   containment, unused workspace dependencies, the SurrealDB version pin and the
//!   compat-shim burn-down.
//!
//! Each gate is *declarative*. The expected state lives in a file next to this crate,
//! so tightening a rule is a diff a reviewer can read, not a code change hidden in a
//! test body.

pub mod affected;
pub mod boundaries;
pub mod composition;
pub mod gates;
pub mod panics;
pub mod sources;

use std::path::{Path, PathBuf};

/// The repository root.
///
/// The gates are tests, so they run with the working directory set to the crate's
/// directory. Walking up to the workspace root keeps them working from anywhere.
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

/// The directory holding the gate declarations.
pub fn declarations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The workspace crates directory.
pub fn crates_dir() -> PathBuf {
    repo_root().join("crates")
}

/// The workspace manifest.
pub fn workspace_manifest() -> PathBuf {
    repo_root().join("Cargo.toml")
}
