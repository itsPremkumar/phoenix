//! Tiny shared helpers used by both the extracted OAuth and provider crates.
//! Keeping them here breaks the `oauth <-> providers` cycle that would
//! otherwise make either extraction impossible.

/// Ephemeral cache-control JSON shared by Anthropic and OpenAI-compatible
/// providers. Moved verbatim from `oauth::http_util::cache_control_json`.
pub fn cache_control_json(ttl: Option<&'static str>) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert("type".into(), serde_json::json!("ephemeral"));
    if let Some(ttl) = ttl {
        map.insert("ttl".into(), serde_json::json!(ttl));
    }
    serde_json::Value::Object(map)
}

const JWT_CLAIM_PATH: &str = "https://api.openai.com/auth";

/// Extracts the ChatGPT account id from a Codex access-token JWT.
/// Moved verbatim from `providers::openai_codex_responses::request::extract_account_id`.
pub fn extract_account_id(token: &str) -> Result<String, String> {
    use base64::Engine as _;

    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err("Invalid token".to_string());
    }
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|_| "Invalid token".to_string())?;
    let payload: serde_json::Value =
        serde_json::from_slice(&payload).map_err(|_| "Invalid token".to_string())?;
    let account_id = payload
        .get(JWT_CLAIM_PATH)
        .and_then(|claims| claims.get("chatgpt_account_id"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "No account ID in token".to_string())?;
    Ok(account_id.to_string())
}
