//! Support helpers copied from peer_discovery for the peer route crate.
use serde_json::{json, Value};

const MAX_PEER_ID_BYTES: usize = 128;

fn valid_peer_id(peer_id: &str) -> bool {
    !peer_id.is_empty()
        && peer_id.len() <= MAX_PEER_ID_BYTES
        && peer_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

fn bounded_string_list(value: Option<&Value>, max_items: usize, max_length: usize) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|item| {
            !item.is_empty() && item.len() <= max_length && !item.chars().any(char::is_control)
        })
        .take(max_items)
        .map(str::to_owned)
        .collect()
}

pub fn bounded_skills(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|skill| match skill {
            Value::String(name)
                if !name.trim().is_empty()
                    && name.len() <= 128
                    && !name.chars().any(char::is_control) =>
            {
                Some(json!(name.trim()))
            }
            Value::Object(skill) => {
                let mut sanitized = serde_json::Map::new();
                for key in ["id", "name", "skill", "description"] {
                    if let Some(value) = skill.get(key).and_then(Value::as_str).filter(|value| {
                        !value.trim().is_empty()
                            && value.len() <= if key == "description" { 512 } else { 128 }
                            && !value.chars().any(char::is_control)
                    }) {
                        sanitized.insert(key.to_owned(), json!(value.trim()));
                    }
                }
                (!sanitized.is_empty()).then_some(Value::Object(sanitized))
            }
            _ => None,
        })
        .take(64)
        .collect()
}

pub fn sanitize_card(raw: &Value, local_id: Option<&str>, source: &str) -> Option<Value> {
    let object = raw.as_object()?;
    if object.get("protocol").and_then(Value::as_str) != Some("alpha-a2a")
        || object.get("protocol_version").and_then(Value::as_str) != Some("1.0")
    {
        return None;
    }
    let agent_id = object.get("agent_id")?.as_str()?.trim();
    if !valid_peer_id(agent_id) || local_id == Some(agent_id) {
        return None;
    }
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(agent_id);
    if name.trim().is_empty() || name.len() > 120 || name.chars().any(char::is_control) {
        return None;
    }
    let url = object.get("url")?.as_str()?.trim();
    if url.len() > 2048 || url.bytes().any(|byte| byte < 0x20) {
        return None;
    }
    let parsed_http = url::Url::parse(url).ok()?;
    super::peer_delivery::validate_peer_url(&parsed_http, &["http", "https"]).ok()?;
    let websocket_url = match object.get("websocket_url").and_then(Value::as_str) {
        Some(raw_url) => {
            if raw_url.len() > 2048 || raw_url.bytes().any(|byte| byte < 0x20) {
                return None;
            }
            let parsed = url::Url::parse(raw_url.trim()).ok()?;
            super::peer_delivery::validate_peer_url(&parsed, &["ws", "wss"]).ok()?;
            Some(raw_url.trim().to_owned())
        }
        None => None,
    };
    let description = object
        .get("description")
        .and_then(Value::as_str)
        .filter(|value| value.len() <= 1000 && !value.chars().any(char::is_control))
        .unwrap_or("");
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .filter(|value| value.len() <= 64 && !value.chars().any(char::is_control))
        .unwrap_or("unknown");
    let capabilities = bounded_string_list(object.get("capabilities"), 64, 64);
    let skills = bounded_skills(object.get("skills"));
    let supports = bounded_string_list(object.get("supports"), 32, 64);
    Some(json!({
        "protocol": "alpha-a2a",
        "protocol_version": "1.0",
        "card_type": "application/alpha-peer-card+json",
        "agent_id": agent_id,
        "name": name,
        "description": description,
        "version": version,
        "url": url,
        "websocket_url": websocket_url,
        "preferred_transport": object.get("preferred_transport").and_then(Value::as_str).filter(|value| value.len() <= 32 && !value.chars().any(char::is_control)).unwrap_or("HTTP"),
        "capabilities": capabilities,
        "skills": skills,
        "supports": supports,
        "pairing_required": true,
        "issued_at": object.get("issued_at").and_then(Value::as_str).filter(|value| value.len() <= 64),
        "source": source,
        "trust": "discovered",
    }))
}
