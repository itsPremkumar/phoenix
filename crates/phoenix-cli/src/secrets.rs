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
            let plan = phoenix_secrets::Plan::read(&path)?;
            plan.validate()
                .map_err(|error| anyhow::anyhow!("the plan is invalid: {error}"))?;
            println!("The plan at `{}` is valid.", path.display());
            for target in &plan.targets {
                println!(
                    "  {} <- {}",
                    target.path,
                    target.reference.describe()
                );
            }
            Ok(())
        }
        SecretsSubcommand::Apply {
            path,
            scrub,
            dry_run,
        } => {
            let plan = phoenix_secrets::Plan::read(&path)?;
            let report = phoenix_secrets::apply::apply(&plan, &store, dry_run, scrub)
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            if report.dry_run {
                println!("Nothing was written. The plan would change:");
            } else {
                println!("The plan was applied.");
            }
            for (index, outcome) in report.outcomes.iter().enumerate() {
                let target = &plan.targets[index];
                let description = match outcome {
                    phoenix_secrets::ApplyOutcome::Written => "written",
                    phoenix_secrets::ApplyOutcome::Unchanged => "unchanged",
                    phoenix_secrets::ApplyOutcome::Skipped(reason) => {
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
            let plan = serde_json::json!({
                "version": 1,
                "protocolVersion": 1,
                "targets": [{
                    "type": "auth-store.apiKey",
                    "path": format!("providers.{provider}"),
                    "pathSegments": ["providers", provider],
                    "providerId": provider,
                    "ref": {"source": "env", "id": from_env},
                }],
            });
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
