//! `phoenix secrets` — declarative credential plans.
//!
//! A plan says where a credential should live and where it comes from. Applying it
//! validates the whole plan first, snapshots what it is about to change, writes, and rolls
//! back if a later write fails.

use anyhow::{Context, Result};
use phoenix_config::Config;
use phoenix_security::auth_store_path;

use crate::cli::{SecretsArgs, SecretsSubcommand};

/// Run `phoenix secrets`.
pub async fn run(args: SecretsArgs) -> Result<()> {
    let _config = Config::load().unwrap_or_default();
    let store = auth_store_path();
    match args.command {
        SecretsSubcommand::Validate { path } => {
            let plan = phoenix_security::secrets::Plan::read(&path)?;
            plan.validate()
                .map_err(|error| anyhow::anyhow!("the plan is invalid: {error}"))?;
            println!("The plan at `{}` is valid.", path.display());
            for target in &plan.targets {
                println!("  {} <- {}", target.path, target.reference.describe());
            }
            Ok(())
        }
        SecretsSubcommand::Apply {
            path,
            scrub,
            dry_run,
        } => {
            let plan = phoenix_security::secrets::Plan::read(&path)?;
            let report = phoenix_security::secrets::apply::apply(&plan, &store, dry_run, scrub)
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            if report.dry_run {
                println!("Nothing was written. The plan would change:");
            } else {
                println!("The plan was applied.");
            }
            for (index, outcome) in report.outcomes.iter().enumerate() {
                let target = &plan.targets[index];
                let description = match outcome {
                    phoenix_security::secrets::ApplyOutcome::Written => "written",
                    phoenix_security::secrets::ApplyOutcome::Unchanged => "unchanged",
                    phoenix_security::secrets::ApplyOutcome::Skipped(_reason) => {
                        return Ok(());
                    }
                };
                println!("  {:<40} {description}", target.path);
            }
            if !report.scrubbed.is_empty() {
                println!("Scrubbed {} source file(s).", report.scrubbed.len());
            }
            Ok(())
        }
        SecretsSubcommand::Plan {
            provider,
            from_env,
            output,
        } => {
            if provider.trim().is_empty() || provider.contains(['/', '\\']) {
                anyhow::bail!("the provider id must be a non-empty, path-free identifier");
            }
            // The plan is built from the type itself, so the file format and the reader can
            // never drift apart.
            let plan = phoenix_security::secrets::Plan {
                version: 1,
                protocol_version: 1,
                targets: vec![phoenix_security::secrets::PlanTarget {
                    target_type: phoenix_security::secrets::TargetType::AuthStoreApiKey,
                    path: format!("providers.{provider}"),
                    path_segments: Some(vec!["providers".into(), provider.clone()]),
                    provider_id: Some(provider.clone()),
                    file: None,
                    reference: phoenix_security::secrets::SecretRef::env(from_env),
                }],
                provider_upserts: Default::default(),
                provider_deletes: Vec::new(),
            };
            let text = serde_json::to_string_pretty(&plan)?;
            std::fs::write(&output, &text)
                .with_context(|| format!("cannot write `{}`", output.display()))?;
            println!(
                "Wrote a plan for provider `{provider}` to `{}`.",
                output.display()
            );
            println!(
                "Apply it with `phoenix secrets apply {}` (add --scrub to remove the plaintext).",
                output.display()
            );
            Ok(())
        }
    }
}
