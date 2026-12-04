use anyhow::Result;
use serde::Deserialize;

const MANIFEST: &str = include_str!("../../../../OWNERS.toml");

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

#[derive(Debug, Clone)]
pub struct Crate {
    pub name: String,
    pub path: String,
    pub role: String,
    pub status: String,
    pub concern: String,
    pub owner: String,
    pub shadows: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub role: Option<String>,
    pub status: Option<String>,
    pub concern: Option<String>,
    pub shadows_only: bool,
    pub json: bool,
}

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

pub fn run(options: Options) -> Result<()> {
    let mut crates = manifest();
    if let Some(role) = options.role.as_deref().filter(|role| !role.is_empty()) {
        crates.retain(|entry| entry.role == role);
    }
    if let Some(status) = options
        .status
        .as_deref()
        .filter(|status| !status.is_empty())
    {
        crates.retain(|entry| entry.status == status);
    }
    if let Some(concern) = options
        .concern
        .as_deref()
        .filter(|concern| !concern.is_empty())
    {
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
