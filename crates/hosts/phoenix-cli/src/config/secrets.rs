use anyhow::{Context, Result};
use phoenix_config::Config;
use phoenix_security::auth_store_path;

use crate::cli::{SecretsArgs, SecretsSubcommand};

/// Describe one apply outcome for the operator. Skipped outcomes carry a reason
/// that must be shown; they are never collapsed into a silent success.
fn outcome_label(
    outcome: &phoenix_security::secrets::ApplyOutcome,
) -> (&'static str, Option<&str>) {
    use phoenix_security::secrets::ApplyOutcome;
    match outcome {
        ApplyOutcome::Written => ("written", None),
        ApplyOutcome::Unchanged => ("unchanged", None),
        ApplyOutcome::Skipped(reason) => ("skipped", Some(reason.as_str())),
    }
}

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
            // Do not claim success before inspecting every outcome.
            if report.dry_run {
                println!("Dry run — nothing was written. The plan would change:");
            } else {
                println!("Applying the plan:");
            }
            let mut skipped = Vec::new();
            for (index, outcome) in report.outcomes.iter().enumerate() {
                let target = &plan.targets[index];
                let (label, reason) = outcome_label(outcome);
                match reason {
                    Some(reason) => {
                        println!("  {:<40} {} — {}", target.path, label, reason);
                        skipped.push(format!("{}: {reason}", target.path));
                    }
                    None => println!("  {:<40} {}", target.path, label),
                }
            }
            if !report.scrubbed.is_empty() {
                println!("Scrubbed {} source file(s).", report.scrubbed.len());
            }
            if !skipped.is_empty() {
                anyhow::bail!(
                    "the plan was not fully applied; {} target(s) skipped: {}",
                    skipped.len(),
                    skipped.join("; ")
                );
            }
            if !report.dry_run {
                println!("The plan was applied.");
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

#[cfg(test)]
mod tests {
    use super::outcome_label;
    use phoenix_security::secrets::ApplyOutcome;

    #[test]
    fn skips_are_labelled_with_their_reason() {
        assert_eq!(outcome_label(&ApplyOutcome::Written), ("written", None));
        assert_eq!(outcome_label(&ApplyOutcome::Unchanged), ("unchanged", None));
        let skipped = ApplyOutcome::Skipped("env var missing".into());
        let (label, reason) = outcome_label(&skipped);
        assert_eq!(label, "skipped");
        assert_eq!(reason, Some("env var missing"));
    }
}
