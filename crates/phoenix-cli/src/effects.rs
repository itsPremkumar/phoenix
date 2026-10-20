//! `phoenix effects` — read the side-effect journal and reconcile what it cannot explain.
//!
//! A side effect is a call that may have changed something outside the process. When the
//! runtime stopped while such a call was in flight, the effect stays `unknown`: it may or
//! may not have taken effect, so a human records a verdict for it.

use anyhow::{bail, Result};
use phoenix_config::Config;
use phoenix_storage::effects::EffectVerdict;

pub async fn list(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let summary = store.side_effect_summary().await?;
    let effects = store.list_unaccounted_side_effects(200).await?;
    if json {
        for effect in &effects {
            println!(
                "{}",
                serde_json::json!({
                    "id": effect.id,
                    "run_id": effect.run_id,
                    "tool": effect.tool,
                    "level": effect.level,
                    "status": effect.status,
                    "payload_digest": effect.payload_digest,
                    "created_at": effect.created_at,
                })
            );
        }
        return Ok(());
    }
    println!(
        "{} unaccounted effect(s); by status: {}",
        summary.unaccounted,
        summary
            .by_status
            .iter()
            .map(|(status, count)| format!("{status}={count}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    if let Some(age) = summary.oldest_unaccounted_seconds {
        println!("the oldest unaccounted effect is {age} seconds old");
    }
    for effect in &effects {
        println!(
            "  {}  {:<10} {:<22} {}  {}",
            effect.id,
            effect.level,
            effect.tool,
            effect.status,
            effect.created_at
        );
    }
    Ok(())
}

pub async fn reconcile(id: &str, verdict: &str, note: Option<&str>) -> Result<()> {
    let Some(verdict) = EffectVerdict::parse(verdict) else {
        bail!("the verdict must be ok, failed or unknown");
    };
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    match store.reconcile_side_effect(id, verdict, note).await? {
        Some(effect) => {
            println!(
                "reconciled {} as {} ({})",
                effect.id,
                effect.verdict.as_deref().unwrap_or("unknown"),
                effect.tool
            );
            Ok(())
        }
        None => bail!("no effect with that identifier is waiting for a verdict"),
    }
}
