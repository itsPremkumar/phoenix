//! `phoenix models list` — inspect the configured model catalog.

use anyhow::Result;
use phoenix_config::Config;

/// Run `phoenix models list`.
pub fn list(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    // The default may be an alias; resolve it so the marker lands on the right row.
    let default_id = config
        .default_model
        .as_deref()
        .and_then(|name| config.resolve_model_id(name))
        .or_else(|| config.default_model.clone());
    if json {
        let payload = serde_json::json!({
            "default_model": default_id,
            "models": config.models.iter().map(|model| serde_json::json!({
                "id": model.id,
                "provider": model.provider,
                "model": model.model,
                "display_name": model.display_name,
                "aliases": model.aliases,
                "default": default_id.as_deref() == Some(model.id.as_str()),
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    println!(
        "{:<32} {:<14} {:<24} {}",
        "ID", "PROVIDER", "MODEL", "ALIASES"
    );
    for model in &config.models {
        let marker = if default_id.as_deref() == Some(model.id.as_str()) {
            " (default)"
        } else {
            ""
        };
        println!(
            "{:<32} {:<14} {:<24} {}{}",
            model.id,
            model.provider,
            model.model,
            model.aliases.join(", "),
            marker
        );
    }
    if config.models.is_empty() {
        println!("(no models configured)");
    }
    Ok(())
}
