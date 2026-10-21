//! `phoenix learn` — the learning loop's operator surface.
//!
//! The curator, the ledger and the learning graph are all inspection and maintenance
//! surfaces. The commands here never write a skill without an explicit request, and every
//! destructive action (archiving) is recoverable.

use crate::cli::{LearnArgs, LearnSubcommand};
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Duration, Utc};
use phoenix_learning::{Curator, CuratorConfig, MemoryCard, SkillCard, SkillLedger};
use phoenix_skills::SkillLibrary;

pub fn run(args: LearnArgs) -> Result<()> {
    let user_root = phoenix_skills::default_skill_dirs(None)
        .into_iter()
        .next()
        .context("could not determine Phoenix skill home")?;
    let project_root = args
        .workspace
        .as_ref()
        .map(|root| root.join(".phoenix").join("skills"));
    let library = SkillLibrary::new(user_root.clone(), project_root);
    let curator = Curator::new(library.clone(), CuratorConfig::default());
    match args.command {
        LearnSubcommand::CuratorStatus => {
            let last_run = curator.last_run();
            let due = curator.is_due(Utc::now());
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "last_run": last_run.map(|at| at.to_rfc3339()),
                    "due": due,
                    "interval_hours": curator.config().interval_hours,
                    "stale_after_days": curator.config().stale_after_days,
                    "archive_after_days": curator.config().archive_after_days,
                    "backup_keep": curator.config().backup_keep,
                }))?
            );
        }
        LearnSubcommand::CuratorRun { stale_days } => {
            let config = match stale_days {
                Some(days) => {
                    if !(0..=3650).contains(&days) {
                        bail!("--stale-days must be between 0 and 3650");
                    }
                    CuratorConfig {
                        archive_after_days: days,
                        ..Default::default()
                    }
                }
                None => CuratorConfig::default(),
            };
            let curator = Curator::new(library, config);
            let report = curator.run(Utc::now())?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        LearnSubcommand::Backups => {
            let backups = curator.backups();
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &backups
                        .iter()
                        .map(|path| path.to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                )?
            );
        }
        LearnSubcommand::Restore { backup, skill } => {
            let candidate = curator
                .backups()
                .into_iter()
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .map(|name| name == backup)
                        .unwrap_or(false)
                })
                .with_context(|| format!("no backup named `{backup}`"))?;
            if !curator.restore_from_backup(&candidate, &skill)? {
                bail!("the backup does not contain a skill named `{skill}`");
            }
            println!("Restored {skill} from {backup}");
        }
        LearnSubcommand::Ledger => {
            let entries = SkillLedger::new(user_root).entries()?;
            println!("{}", serde_json::to_string_pretty(&entries)?);
        }
        LearnSubcommand::Graph => {
            let graph = build_graph(&library)?;
            println!("{}", serde_json::to_string_pretty(&graph)?);
        }
        LearnSubcommand::Prompt { request } => {
            println!("{}", phoenix_learning::build_learn_prompt(&request));
        }
    }
    Ok(())
}

/// Build the learning graph from the skill library and the curated memory files.
fn build_graph(library: &SkillLibrary) -> Result<phoenix_learning::LearningGraph> {
    let skills: Vec<SkillCard> = library
        .list()?
        .into_iter()
        .map(|skill| SkillCard {
            name: skill.name,
            category: "skills".to_string(),
            agent_created: skill.agent_created,
            use_count: skill.use_count,
            related: Vec::new(),
            body: std::fs::read_to_string(skill.path).unwrap_or_default(),
        })
        .collect();
    let mut memories: Vec<MemoryCard> = Vec::new();
    if let Some(root) = library.user_root() {
        let store =
            phoenix_learning::MemoryStore::new(root.parent().unwrap_or(root).join("memories"));
        for target in [
            phoenix_learning::StoreTarget::Memory,
            phoenix_learning::StoreTarget::User,
        ] {
            for entry in store.read(target)? {
                memories.push(MemoryCard {
                    source: target.file_name().to_string(),
                    content: entry.content,
                    kind: entry.kind,
                });
            }
        }
    }
    Ok(phoenix_learning::build_learning_graph(&skills, &memories))
}

/// The days between two timestamps, for the curator's report.
#[allow(dead_code)]
fn idle_days(now: DateTime<Utc>, then: DateTime<Utc>) -> i64 {
    (now - then).num_days().max(0)
}

/// A convenience for the report's human-readable form.
#[allow(dead_code)]
fn humanise(days: i64) -> String {
    match Duration::days(days) {
        d if d.num_days() == 0 => "today".to_string(),
        d if d.num_days() == 1 => "yesterday".to_string(),
        d => format!("{} days ago", d.num_days()),
    }
}
