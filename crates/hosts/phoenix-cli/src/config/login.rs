use anyhow::{bail, Context, Result};
use phoenix_security::auth_store_path;
use serde_json::{json, Value};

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

/// Bearer credential the CLI presents to the local Phoenix API.
///
/// The machine token configured on the server (`[server] api_token`, usually
/// fed by `PHOENIX_API_TOKEN`) wins; otherwise the session stored by
/// `phoenix auth login` is used. `None` means this CLI holds no credential:
/// callers must say so instead of pretending an anonymous request is
/// authenticated.
pub fn api_credential() -> Option<String> {
    let configured = crate::config::load_config()
        .ok()
        .and_then(|config| config.server.api_token)
        .map(|token| token.expose().trim().to_string())
        .filter(|token| !token.is_empty());
    configured.or_else(|| {
        load_session()
            .ok()
            .flatten()
            .map(|(_, token)| token)
            .filter(|token| !token.trim().is_empty())
    })
}

pub fn store_session(email: &str, token: &str) -> Result<()> {
    let mut store = read_store();
    let sessions = store
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("credential store is corrupt"))?;
    sessions.insert(
        "session".to_string(),
        json!({"email": email, "token": token}),
    );
    write_store(&store)
}

pub fn load_session() -> Result<Option<(String, String)>> {
    let store = read_store();
    let Some(session) = store.get("session").and_then(Value::as_object) else {
        return Ok(None);
    };
    let email = session
        .get("email")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let token = session
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if email.is_empty() || token.is_empty() {
        return Ok(None);
    }
    Ok(Some((email.to_string(), token.to_string())))
}

pub fn clear_session() -> Result<()> {
    let mut store = read_store();
    if let Some(root) = store.as_object_mut() {
        root.remove("session");
    }
    write_store(&store)
}
