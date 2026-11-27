use crate::cli::{SkillsArgs, SkillsSubcommand};
use anyhow::{bail, Context, Result};
use phoenix_skills::SkillLibrary;

pub fn run(args: SkillsArgs) -> Result<()> {
    let user_root = phoenix_skills::default_skill_dirs(None)
        .into_iter()
        .next()
        .context("could not determine Phoenix skill home")?;
    let project_root = args
        .workspace
        .map(|root| root.join(".phoenix").join("skills"));
    let library = SkillLibrary::new(user_root, project_root);
    match args.command {
        SkillsSubcommand::List => {
            eprintln!(
                "note: this lists locally installed user/project skills only; \
                 `phoenix skills catalogue` lists bundled skills and the API lists custom skills"
            );
            println!("{}", serde_json::to_string_pretty(&library.list()?)?)
        }
        SkillsSubcommand::Catalogue => {
            let catalogue: Vec<serde_json::Value> = phoenix_skills::bundled_skills()
                .into_iter()
                .map(|skill| {
                    serde_json::json!({
                        "name": skill.name,
                        "description": skill.description,
                        "version": skill.version,
                        "source": skill.source.as_str(),
                        "trust": skill.trust.as_str(),
                        "activation": {
                            "keywords": skill.activation.keywords,
                            "exclude_keywords": skill.activation.exclude_keywords,
                            "patterns": skill.activation.patterns,
                            "tags": skill.activation.tags,
                            "max_context_tokens": skill.activation.effective_max_context_tokens(),
                        },
                        "tools": skill.required_tools,
                    })
                })
                .collect();
            println!("{}", serde_json::to_string_pretty(&catalogue)?);
        }
        SkillsSubcommand::Pending => {
            println!("{}", serde_json::to_string_pretty(&library.pending()?)?)
        }
        SkillsSubcommand::Approve(args) => {
            let skill = library.approve_pending(&args.name)?;
            println!("Approved proposal for {}", skill.name);
        }
        SkillsSubcommand::Reject(args) => {
            library.reject_pending(&args.name)?;
            println!("Rejected proposal {}", args.name);
        }
        SkillsSubcommand::Pin(args) => {
            library.set_pinned(&args.name, true)?;
            println!("Pinned {}", args.name);
        }
        SkillsSubcommand::Unpin(args) => {
            library.set_pinned(&args.name, false)?;
            println!("Unpinned {}", args.name);
        }
        SkillsSubcommand::Adopt(args) => {
            library.adopt(&args.name)?;
            println!("Adopted {} into curator management", args.name);
        }
        SkillsSubcommand::Archive(args) => {
            let id = library.archive(&args.name)?;
            println!("Archived {} as {} (recoverable)", args.name, id);
        }
        SkillsSubcommand::Restore(args) => {
            let name = library.restore(&args.name)?;
            println!("Restored {}", name);
        }
        SkillsSubcommand::Curate { stale_days } => {
            if !(1..=3650).contains(&stale_days) {
                bail!("--stale-days must be between 1 and 3650");
            }
            let archived =
                library.archive_stale(chrono::Duration::days(stale_days), chrono::Utc::now())?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &archived
                        .iter()
                        .map(|(name, id)| serde_json::json!({"name":name,"archive_id":id}))
                        .collect::<Vec<_>>()
                )?
            );
        }
    }
    Ok(())
}
