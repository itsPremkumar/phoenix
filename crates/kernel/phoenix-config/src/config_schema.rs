//! Rust-owned schema for every checked-in JSON/TOML config file.
//!
//! `phoenix-config` already owns config loading; it also owns the description
//! of what a valid config file looks like. `qa/config-schema.json` is
//! emitted from [`schema`] (see `src/bin/emit-config-schema.rs`) and is consumed
//! by `scripts/config-schema-check.mjs`, so CI no longer carries a private copy
//! of the validation rules. Changing a config file's required keys changes one
//! Rust function, one generated JSON file, and nothing in the workflow.

use serde_json::{json, Value};

/// Schema version understood by `scripts/config-schema-check.mjs`.
pub const SCHEMA_VERSION: u32 = 1;

fn non_empty_string() -> Value {
    json!({ "kind": "nonEmptyString" })
}

fn port() -> Value {
    json!({ "kind": "port" })
}

fn host() -> Value {
    json!({ "kind": "host", "maxLength": 253 })
}

fn object(required: &[&str], properties: &Value) -> Value {
    json!({ "kind": "object", "required": required, "properties": properties })
}

fn endpoints_rule() -> Value {
    object(
        &[
            "host",
            "phoenix",
            "dev_ui",
            "surreal",
            "ollama",
            "lm_studio",
            "vllm",
            "peer_hints",
            "otlp",
        ],
        &json!({
            "host": host(),
            "phoenix": port(),
            "dev_ui": port(),
            "surreal": port(),
            "ollama": port(),
            "lm_studio": port(),
            "vllm": port(),
            "peer_hints": port(),
            "otlp": port(),
        }),
    )
}

fn owner_rule() -> Value {
    let mut rule = object(
        &[
            "local_owner_scope",
            "legacy_owner",
            "owner_role",
            "session_cookie",
        ],
        &json!({
            "local_owner_scope": { "kind": "token", "maxLength": 128 },
            "legacy_owner": { "kind": "token", "maxLength": 128 },
            "owner_role": { "kind": "noWhitespaceString", "maxLength": 128 },
            "session_cookie": { "kind": "noWhitespaceString", "maxLength": 128 },
        }),
    );
    if let Some(map) = rule.as_object_mut() {
        map.insert(
            "distinct".to_string(),
            json!([["local_owner_scope", "legacy_owner"]]),
        );
    }
    rule
}

fn quota_claims_rule() -> Value {
    object(
        &["providers"],
        &json!({
            "providers": {
                "kind": "arrayOfObjects",
                "required": ["id", "label", "claim", "tier"],
                "properties": {
                    "id": non_empty_string(),
                    "label": non_empty_string(),
                    "claim": non_empty_string(),
                    "tier": non_empty_string(),
                }
            },
            "tierLabels": { "kind": "stringMap", "optional": true },
        }),
    )
}

fn protocol_rule() -> Value {
    object(
        &["storageKeys", "invite", "sseKeys"],
        &json!({
            "storageKeys": {
                "kind": "object",
                "required": ["history", "operatorName", "themeMode", "density"],
                "properties": {
                    "history": non_empty_string(),
                    "operatorName": non_empty_string(),
                    "themeMode": non_empty_string(),
                    "density": non_empty_string(),
                }
            },
            "invite": {
                "kind": "object",
                "required": ["uriScheme"],
                "properties": { "uriScheme": non_empty_string() }
            },
            "sseKeys": {
                "kind": "object",
                "required": ["toolMeta", "toolReceipt"],
                "properties": {
                    "toolMeta": non_empty_string(),
                    "toolReceipt": non_empty_string(),
                }
            },
        }),
    )
}

fn security_redaction_rule() -> Value {
    object(
        &[
            "secret_prefixes",
            "sensitive_key_hints",
            "protected_names",
            "protected_fragments",
            "key_prefix_min_lengths",
            "sets",
        ],
        &json!({
            "secret_prefixes": { "kind": "array" },
            "sensitive_key_hints": { "kind": "array" },
            "protected_names": { "kind": "array" },
            "protected_fragments": { "kind": "array" },
            "key_prefix_min_lengths": { "kind": "array" },
            "sets": { "kind": "object" },
        }),
    )
}

fn provider_rule() -> Value {
    object(
        &[
            "name",
            "engine",
            "display_name",
            "base_url",
            "models",
            "supports_streaming",
        ],
        &json!({
            "name": non_empty_string(),
            "engine": non_empty_string(),
            "display_name": non_empty_string(),
            "base_url": non_empty_string(),
            "supports_streaming": { "kind": "boolean" },
            "models": {
                "kind": "arrayOfObjects",
                "required": ["name"],
                "properties": { "name": non_empty_string() }
            },
        }),
    )
}

/// The complete, generated schema. This is the single source of truth for CI's
/// config validation; the checked-in JSON is its serialized form.
#[must_use]
pub fn schema() -> Value {
    json!({
        "schemaVersion": SCHEMA_VERSION,
        "generator": "phoenix-config::config_schema::schema",
        "description": "Validation rules for checked-in config files; generated from Rust.",
        "files": [
            {
                "id": "endpoints",
                "path": "config/endpoints.json",
                "rule": endpoints_rule()
            },
            {
                "id": "owner",
                "path": "config/owner.json",
                "rule": owner_rule()
            },
            {
                "id": "quota-claims",
                "path": "config/catalogs/quota-claims.json",
                "rule": quota_claims_rule()
            },
            {
                "id": "protocol",
                "path": "config/protocol.json",
                "rule": protocol_rule()
            },
            {
                "id": "security-redaction",
                "path": "config/security-redaction.json",
                "rule": security_redaction_rule()
            }
        ],
        "directories": [
            {
                "id": "provider-catalogs",
                "dir": "config/catalogs/providers",
                "extension": ".json",
                "optional": true,
                "rule": provider_rule()
            },
            {
                "id": "defaults",
                "dir": "config/defaults",
                "extension": ".toml",
                "optional": true,
                "toml": { "requiredTable": "defaults", "minValues": 1 }
            }
        ]
    })
}

/// Serialized form written to `qa/config-schema.json`.
///
/// # Errors
///
/// Returns an error if the schema cannot be serialized to JSON.
pub fn schema_json() -> Result<String, serde_json::Error> {
    let pretty = serde_json::to_string_pretty(&schema())?;
    Ok(format!("{pretty}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::path::PathBuf;

    fn checked_in_schema_path() -> PathBuf {
        // crates/kernel/phoenix-config -> workspace root.
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join("qa/config-schema.json")
    }

    /// Set `PHOENIX_EMIT_CONFIG_SCHEMA=1` to regenerate the checked-in artifact:
    /// `PHOENIX_EMIT_CONFIG_SCHEMA=1 cargo test -p phoenix-config config_schema`.
    #[test]
    fn checked_in_config_schema_matches_the_rust_source() {
        let path = checked_in_schema_path();
        if env::var_os("PHOENIX_EMIT_CONFIG_SCHEMA").is_some() {
            fs::write(&path, schema_json().expect("serialize config schema"))
                .expect("write generated config schema");
        }
        let text = fs::read_to_string(&path).expect("read qa/config-schema.json");
        let checked_in: Value = serde_json::from_str(&text).expect("parse config schema");
        assert_eq!(
            checked_in,
            schema(),
            "qa/config-schema.json drifted from the Rust-owned schema"
        );
    }

    #[test]
    fn schema_covers_the_files_ci_validates() {
        let schema = schema();
        let files = schema["files"].as_array().expect("files array");
        let paths: Vec<&str> = files
            .iter()
            .map(|entry| entry["path"].as_str().expect("file path"))
            .collect();
        assert_eq!(
            paths,
            vec![
                "config/endpoints.json",
                "config/owner.json",
                "config/catalogs/quota-claims.json",
                "config/protocol.json",
                "config/security-redaction.json",
            ]
        );
        let dirs = schema["directories"].as_array().expect("directories array");
        let dir_paths: Vec<&str> = dirs
            .iter()
            .map(|entry| entry["dir"].as_str().expect("directory path"))
            .collect();
        assert_eq!(
            dir_paths,
            vec!["config/catalogs/providers", "config/defaults"]
        );
    }
}
