//! `phoenix crates` — what every crate in this workspace is.
//!
//! The tree has a hundred and thirty crates, and the question "which crate owns
//! this?" is the question that keeps coming up. The answer lives in
//! `crates/OWNERS.toml`, and this command reads it: every crate with its role in
//! the architecture, whether anything mounts it, the concern it serves, and the
//! crate that owns that concern.
//!
//! The manifest is embedded in the binary, so the answer travels with the
//! program — the same way the tray host and its icon do — and it cannot be
//! out of step with the build that carries it.

use anyhow::Result;
use serde::Deserialize;

/// The owners manifest, embedded so the report travels with the binary.
const MANIFEST: &str = include_str!("../../../../OWNERS.toml");

/// One crate's declaration.
#[derive(Debug, Clone, Deserialize)]
struct RawCrate {
    #[serde(default)]
    name: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    concern: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    shadows: Vec<String>,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    #[serde(default)]
    crates: Vec<RawCrate>,
}

/// One crate in the report.
#[derive(Debug, Clone)]
pub struct Crate {
    /// The crate's package name.
    pub name: String,
    /// Where it lives.
    pub path: String,
    /// What it is in the architecture.
    pub role: String,
    /// Whether anything mounts it.
    pub status: String,
    /// The concern it serves.
    pub concern: String,
    /// The crate that owns that concern.
    pub owner: String,
    /// The crates that serve the same concern.
    pub shadows: Vec<String>,
    /// Why a crate that nothing mounts is still here.
    pub reason: Option<String>,
}

/// What the command was asked for.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Only crates with this role.
    pub role: Option<String>,
    /// Only crates with this status.
    pub status: Option<String>,
    /// Only crates serving this concern.
    pub concern: Option<String>,
    /// Only crates that shadow another owner.
    pub shadows_only: bool,
    /// Emit the report as JSON.
    pub json: bool,
}

/// Read the manifest.
fn manifest() -> Vec<Crate> {
    let raw: RawManifest = match toml::from_str(MANIFEST) {
        Ok(raw) => raw,
        Err(_) => return Vec::new(),
    };
    raw.crates
        .into_iter()
        .map(|entry| Crate {
            name: entry.name,
            path: entry.path,
            role: entry.role,
            status: entry.status,
            concern: entry.concern,
            owner: entry.owner,
            shadows: entry.shadows,
            reason: entry.reason,
        })
        .collect()
}

/// Run the command.
pub fn run(options: Options) -> Result<()> {
    let mut crates = manifest();
    if let Some(role) = options.role.as_deref().filter(|role| !role.is_empty()) {
        crates.retain(|entry| entry.role == role);
    }
    if let Some(status) = options.status.as_deref().filter(|status| !status.is_empty()) {
        crates.retain(|entry| entry.status == status);
    }
    if let Some(concern) = options.concern.as_deref().filter(|concern| !concern.is_empty()) {
        crates.retain(|entry| entry.concern == concern);
    }
    if options.shadows_only {
        crates.retain(|entry| !entry.shadows.is_empty());
    }
    crates.sort_by(|left, right| {
        left.role
            .cmp(&right.role)
            .then_with(|| left.concern.cmp(&right.concern))
            .then_with(|| left.name.cmp(&right.name))
    });

    if options.json {
        let payload = serde_json::json!({
            "crates": crates.len(),
            "rows": crates.iter().map(|entry| serde_json::json!({
                "name": entry.name,
                "path": entry.path,
                "role": entry.role,
                "status": entry.status,
                "concern": entry.concern,
                "owner": entry.owner,
                "shadows": entry.shadows,
                "reason": entry.reason,
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    if crates.is_empty() {
        println!("no crate matches that filter.");
        return Ok(());
    }

    println!(
        "{:<40} {:<9} {:<10} {:<28} {}",
        "CRATE", "ROLE", "STATUS", "CONCERN", "OWNER"
    );
    for entry in &crates {
        let owner = if entry.owner == entry.name {
            "-".to_string()
        } else {
            entry.owner.clone()
        };
        println!(
            "{:<40} {:<9} {:<10} {:<28} {}",
            entry.name, entry.role, entry.status, entry.concern, owner
        );
        if !entry.shadows.is_empty() {
            println!(
                "{:<40} {:<9} {:<10} {:<28} also served by: {}",
                "",
                "",
                "",
                "",
                entry.shadows.join(", ")
            );
        }
        if let Some(reason) = entry.reason.as_deref().filter(|reason| !reason.is_empty()) {
            println!("{:<40} {}", "", reason);
        }
    }
    println!(
        "\n{} crate(s). The owners manifest is crates/OWNERS.toml.",
        crates.len()
    );
    Ok(())
}
