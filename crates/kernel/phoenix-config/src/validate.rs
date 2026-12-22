//! Dependency-light validation for the JSON config files owned by `phoenix-config`.
//!
//! `validate_endpoints_json` mirrors `config/schema/endpoints.schema.json`: it
//! checks that every documented key is present and that every port is a real
//! integer in the valid TCP range. The schema file is stricter (it also rejects
//! unknown keys), but both must agree on the required keys and ranges.

use serde_json::Value;

/// Keys that must be present in `config/endpoints.json`.
const REQUIRED_KEYS: [&str; 9] = [
    "host",
    "phoenix",
    "dev_ui",
    "surreal",
    "ollama",
    "lm_studio",
    "vllm",
    "peer_hints",
    "otlp",
];

/// Subset of `REQUIRED_KEYS` whose values must be TCP ports.
const PORT_KEYS: [&str; 8] = [
    "phoenix",
    "dev_ui",
    "surreal",
    "ollama",
    "lm_studio",
    "vllm",
    "peer_hints",
    "otlp",
];

/// Validate the raw contents of `config/endpoints.json`.
///
/// Returns `Ok(())` when all nine keys are present, `host` is a non-empty
/// string, and every port is an integer between 1 and 65535 inclusive.
/// Otherwise returns a human-readable description of the first problem.
///
/// # Errors
///
/// Returns a description of the first problem when `raw` is not valid JSON,
/// is not a JSON object, is missing a required key, has a non-string, empty
/// or URL-unsafe `host`, or has a port outside `1..=65535`.
pub fn validate_endpoints_json(raw: &str) -> Result<(), String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|error| format!("invalid endpoints JSON: {error}"))?;

    let object = parsed
        .as_object()
        .ok_or_else(|| "endpoints config must be a JSON object".to_string())?;

    for key in REQUIRED_KEYS {
        if !object.contains_key(key) {
            return Err(format!("missing required key `{key}`"));
        }
    }

    let host = object["host"]
        .as_str()
        .ok_or_else(|| "`host` must be a string".to_string())?;
    if host.trim().is_empty() {
        return Err("`host` must not be empty".to_string());
    }
    // The host is interpolated into health/announce URLs. Spaces, URL
    // delimiters and control characters would produce a URL pointing at a
    // different origin, or allow header injection when the URL is logged.
    let bracketed_ipv6 = host.starts_with('[') && host.ends_with(']');
    if host.len() > 253
        || host.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '/' | '\\' | '@' | '?' | '#')
                || (c == ':' && !bracketed_ipv6)
        })
    {
        return Err(
            "`host` must be a hostname, IPv4 address or bracketed IPv6 address".to_string(),
        );
    }

    for key in PORT_KEYS {
        let port = object[key]
            .as_u64()
            .ok_or_else(|| format!("`{key}` must be an integer port"))?;
        if !(1..=65535).contains(&port) {
            return Err(format!("`{key}` must be in 1..=65535, got {port}"));
        }
    }

    Ok(())
}

/// Keys that must be present in `config/owner.json`.
const OWNER_KEYS: [&str; 4] = [
    "local_owner_scope",
    "legacy_owner",
    "owner_role",
    "session_cookie",
];

/// Validate the raw contents of `config/owner.json`.
///
/// This mirrors the resolver in `owner.rs`: missing keys, blank values and a
/// local scope equal to the legacy scope are all configuration errors.
///
/// # Errors
///
/// Returns a description of the first problem when `raw` is not valid JSON,
/// is not a JSON object, is missing a required owner key, has a blank or
/// unsafe value, or when the local and legacy scopes are equal.
pub fn validate_owner_json(raw: &str) -> Result<(), String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|error| format!("invalid owner JSON: {error}"))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| "owner config must be a JSON object".to_string())?;
    for key in OWNER_KEYS {
        let value = object
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("missing or non-string owner key `{key}`"))?;
        if value.trim().is_empty() {
            return Err(format!("owner key `{key}` must not be empty"));
        }
        // Mirror `OwnerConfig::validate`: the scope values are embedded in
        // quoted SurrealQL, so quotes and separators must be rejected here too.
        if matches!(key, "local_owner_scope" | "legacy_owner")
            && (value.len() > 128
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'))
        {
            return Err(format!(
                "owner key `{key}` may contain only letters, digits, '_' and '-' (1..128 characters)"
            ));
        }
        // Cookie names and role names are not DDL-interpolated, but control
        // characters and whitespace still break HTTP headers and log lines.
        if value.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(format!(
                "owner key `{key}` must not contain whitespace or control characters"
            ));
        }
    }
    if object["local_owner_scope"] == object["legacy_owner"] {
        return Err(
            "owner.local_owner_scope and owner.legacy_owner must differ in config/owner.json"
                .to_string(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Map};

    #[test]
    fn accepts_valid_owner_json() {
        let raw = r#"{
            "local_owner_scope": "team-a",
            "legacy_owner": "__legacy__",
            "owner_role": "owner",
            "session_cookie": "phoenix_session"
        }"#;
        assert!(validate_owner_json(raw).is_ok());
    }

    #[test]
    fn rejects_owner_json_with_ddl_unsafe_scope() {
        let raw = r#"{
            "local_owner_scope": "owner's",
            "legacy_owner": "__legacy__",
            "owner_role": "owner",
            "session_cookie": "phoenix_session"
        }"#;
        let error = validate_owner_json(raw).expect_err("quoted scope must fail");
        assert!(error.contains("local_owner_scope"), "{error}");
    }

    #[test]
    fn accepts_bracketed_ipv6_host() {
        let mut object = valid_object();
        object.insert("host".to_string(), json!("[::1]"));
        assert!(check(object).is_ok());
    }

    #[test]
    fn rejects_url_delimiters_in_host() {
        let mut object = valid_object();
        object.insert("host".to_string(), json!("127.0.0.1/evil"));
        let error = check(object).expect_err("host with a path delimiter must fail");
        assert!(error.contains("host"), "{error}");
    }

    #[test]
    fn rejects_owner_json_with_equal_scopes() {
        let raw = r#"{
            "local_owner_scope": "same",
            "legacy_owner": "same",
            "owner_role": "owner",
            "session_cookie": "phoenix_session"
        }"#;
        let error = validate_owner_json(raw).expect_err("equal scopes must fail");
        assert!(error.contains("config/owner.json"), "{error}");
    }

    fn valid_value() -> Value {
        json!({
            "host": "127.0.0.1",
            "phoenix": 8181,
            "dev_ui": 3000,
            "surreal": 8000,
            "ollama": 11434,
            "lm_studio": 1234,
            "vllm": 8000,
            "peer_hints": 8001,
            "otlp": 4318
        })
    }

    fn valid_object() -> Map<String, Value> {
        valid_value().as_object().unwrap().clone()
    }

    fn check(object: Map<String, Value>) -> Result<(), String> {
        validate_endpoints_json(&Value::Object(object).to_string())
    }

    #[test]
    fn accepts_valid_endpoints_json() {
        assert!(check(valid_object()).is_ok());
    }

    #[test]
    fn rejects_missing_required_key() {
        let mut object = valid_object();
        object.remove("vllm");
        let error = check(object).expect_err("vllm is a required key");
        assert!(error.contains("vllm"), "{error}");
    }

    #[test]
    fn rejects_out_of_range_ports() {
        for (key, port) in [("phoenix", 0), ("otlp", 65_536), ("vllm", -1)] {
            let mut object = valid_object();
            object.insert(key.to_string(), json!(port));
            let error = check(object).expect_err("port outside 1..=65535 must fail");
            assert!(error.contains(key), "{error}");
        }
    }

    #[test]
    fn rejects_non_integer_ports() {
        for bad in [json!("8181"), json!(8181.5), json!(true), json!(null)] {
            let mut object = valid_object();
            object.insert("phoenix".to_string(), bad);
            let error = check(object).expect_err("non-integer port must fail");
            assert!(error.contains("phoenix"), "{error}");
        }
    }

    #[test]
    fn rejects_empty_host() {
        let mut object = valid_object();
        object.insert("host".to_string(), json!("   "));
        let error = check(object).expect_err("empty host must fail");
        assert!(error.contains("host"), "{error}");
    }

    #[test]
    fn rejects_malformed_or_non_object_json() {
        let error = validate_endpoints_json("{not json}").expect_err("malformed JSON must fail");
        assert!(error.contains("invalid endpoints JSON"), "{error}");

        let error = validate_endpoints_json("[]").expect_err("array is not an object");
        assert!(error.contains("must be a JSON object"), "{error}");
    }
}
