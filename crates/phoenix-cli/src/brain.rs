//! `phoenix brain` — the workspace directive surface.

use anyhow::{bail, Result};
use phoenix_brain::CommandCatalog;
use phoenix_config::Config;

use crate::cli::{BrainArgs, BrainSubcommand};

pub async fn run(args: BrainArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let root = phoenix_brain::resolve_root(&config.brain.root);
    match args.command {
        BrainSubcommand::List { json } => {
            let context = phoenix_brain::discover(
                &root,
                &config.brain.core_files,
                &config.brain.contextual_files,
            );
            if json {
                println!("{}", serde_json::to_string_pretty(&context)?);
                return Ok(());
            }
            println!("root: {}", root.display());
            if context.files.is_empty() {
                println!("No directive files yet. Run `phoenix brain seed` to create the templates.");
            } else {
                for file in &context.files {
                    println!(
                        "{:<16} {:<10} {:>8} bytes  {}",
                        file.name,
                        file.role.as_str(),
                        file.bytes,
                        file.owns.as_deref().unwrap_or("")
                    );
                }
            }
            if !context.missing.is_empty() {
                println!("\nConfigured but not on disk: {}", context.missing.join(", "));
            }
        }
        BrainSubcommand::Show { name } => {
            let content = phoenix_brain::load_brain_file(&root, &name)
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            print!("{content}");
        }
        BrainSubcommand::Seed => {
            let report = phoenix_brain::seed_templates(&root)?;
            println!("root: {}", root.display());
            if report.created.is_empty() {
                println!("Nothing to create — every template is already there.");
            } else {
                println!("Created: {}", report.created.join(", "));
            }
            if !report.preserved.is_empty() {
                println!("Preserved: {}", report.preserved.join(", "));
            }
        }
        BrainSubcommand::Backups { name } => {
            let backups = phoenix_brain::safety::list_backups(&root, &name);
            if backups.is_empty() {
                println!("No backups of {name}.");
                return Ok(());
            }
            for backup in backups {
                println!(
                    "{}  {:>8} bytes  {}",
                    backup.created_at.to_rfc3339(),
                    backup.bytes,
                    backup.path.display()
                );
            }
        }
        BrainSubcommand::Proposals => {
            let proposals = store.list_brain_proposals(None, 200).await?;
            if proposals.is_empty() {
                println!("There are no proposals.");
                return Ok(());
            }
            for proposal in proposals {
                println!(
                    "{:<38} {:<12} {:<16} {}",
                    proposal.id, proposal.target_kind, proposal.target_name, proposal.status
                );
            }
        }
        BrainSubcommand::Approve { id } => {
            let proposal = store
                .decide_brain_proposal(&id, "approved", None)
                .await?;
            println!("Approved the proposal {}.", proposal.id);
        }
        BrainSubcommand::Reject { id } => {
            let proposal = store
                .decide_brain_proposal(&id, "rejected", None)
                .await?;
            println!("Rejected the proposal {}.", proposal.id);
        }
    }
    Ok(())
}

/// The merged command catalog.
pub fn command_catalog(config: &Config) -> (CommandCatalog, Option<String>) {
    let path = phoenix_brain::resolve_root(&config.commands.path);
    match CommandCatalog::load(&path) {
        Ok(user) => (CommandCatalog::builtin().merge(user), None),
        Err(error) => (CommandCatalog::builtin(), Some(error.to_string())),
    }
}

/// Fail when the command catalog cannot be read.
#[allow(dead_code)]
fn unusable(error: Option<String>) -> Result<()> {
    match error {
        Some(message) => bail!("{message}"),
        None => Ok(()),
    }
}
