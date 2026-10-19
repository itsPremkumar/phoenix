//! `phoenix login` / `phoenix logout` — local credential store for provider API keys.
//!
//! Codex's `login`/`logout` target ChatGPT accounts; Phoenix has no cloud account, so
//! the local equivalent stores a provider API key in `%APPDATA%\phoenix\auth.json`
//! (or the Unix equivalent) under a provider id. The value is referenced from
//! `phoenix.toml` as `api_key = "phoenix-auth:PROVIDER"`. This keeps secrets out of
//! the configuration file and gives an explicit lifecycle command.

use anyhow::{bail, Context, Result};
use phoenix_security::auth_store_path;
use serde_json::{json, Value};

/// Run `phoenix login`.
pub fn login(provider: &str, api_key: Option<String>) -> Result<()> {
    if provider.is_empty() || provider.contains(['/', '\\']) {
        bail!("provider id must be a non-empty, path-free identifier");
    }
    let key = match api_key {
        Some(value) if !value.trim().is_empty() => value,
        _ => {
            use std::io::Read;
            let mut buffer = String::new();
            std::io::stdin()
                .read_to_string(&mut buffer)
                .context("reading the API key from stdin")?;
            buffer.trim().to_string()
        }
    };
    if key.is_empty() {
        bail!("no API key provided; pass --api-key or pipe the key to stdin");
    }
    let mut store = read_store();
    let providers = store
        .as_object_mut()
        .and_then(|root| {
            root.entry("providers")
                .or_insert_with(|| json!({}))
                .as_object_mut()
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "credential store is corrupt; delete {}",
                auth_store_path().display()
            )
        })?;
    providers.insert(provider.to_string(), Value::String(key));
    write_store(&store)?;
    println!(
        "stored credential for provider `{provider}` in {}",
        auth_store_path().display()
    );
    Ok(())
}

/// Run `phoenix logout`.
pub fn logout(provider: &str) -> Result<()> {
    let mut store = read_store();
    let mut removed = false;
    if let Some(providers) = store.get_mut("providers").and_then(Value::as_object_mut) {
        removed = providers.remove(provider).is_some();
    }
    if removed {
        write_store(&store)?;
        println!("removed credential for provider `{provider}`");
    } else {
        println!("no credential stored for provider `{provider}`");
    }
    Ok(())
}

fn read_store() -> Value {
    let path = auth_store_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|contents| serde_json::from_str(&contents).ok())
        .unwrap_or_else(|| json!({"providers": {}}))
}

fn write_store(store: &Value) -> Result<()> {
    let path = auth_store_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let serialized = serde_json::to_string_pretty(store)?;
    std::fs::write(&path, serialized)
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}
