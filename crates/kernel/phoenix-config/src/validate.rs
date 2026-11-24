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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Map};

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
