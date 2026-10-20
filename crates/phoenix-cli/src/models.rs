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

/// Run `phoenix models providers` — the provider profile catalogue.
pub fn providers(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let registry = config.provider_profiles();
    if json {
        let payload = serde_json::json!({
            "providers": registry.all().iter().map(|profile| serde_json::json!({
                "name": profile.name,
                "display_name": profile.label(),
                "description": profile.description,
                "base_url": profile.base_url,
                "auth_type": profile.auth_type.as_str(),
                "env_vars": profile.env_vars,
                "wire_api": profile.wire_api.as_str(),
                "aliases": profile.aliases,
                "hidden": profile.hidden,
                "default_model": profile.default_model,
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    println!(
        "{:<20} {:<22} {:<22} {}",
        "NAME", "BASE URL", "AUTH", "ENV"
    );
    for profile in registry.all() {
        println!(
            "{:<20} {:<22} {:<22} {}",
            profile.name,
            profile.base_url.clone().unwrap_or_else(|| "-".into()),
            profile.auth_type.as_str(),
            profile.env_vars.join(", ")
        );
    }
    if registry.all().is_empty() {
        println!("(no provider profiles)");
    }
    Ok(())
}
