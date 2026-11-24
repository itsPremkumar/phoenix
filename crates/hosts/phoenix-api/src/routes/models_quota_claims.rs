//! Serves the optional provider quota/pricing claims catalog.
//!
//! The catalog lives at `config/catalogs/quota-claims.json` in the repository.
//! It is deliberately optional: a missing or malformed file must never break
//! the frontend, so every failure path returns an empty-but-valid response.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use axum::{routing::get, Json, Router};
use serde_json::{json, Map, Value};

use crate::AppState;

/// Relative location of the catalog inside the repository.
const RELATIVE_PATH: &str = "config/catalogs/quota-claims.json";

/// Environment variable that overrides the catalog location entirely.
const FILE_ENV: &str = "PHOENIX_QUOTA_CLAIMS_FILE";

/// Parsed catalog, read from disk at most once for the lifetime of the process.
static CLAIMS: OnceLock<Value> = OnceLock::new();

/// The empty shape the frontend can always safely render.
fn empty_response() -> Value {
    json!({"providers": [], "tierLabels": {}, "apex": {}})
}

/// Parse a raw catalog string.
///
/// Returns `None` when the payload is not a JSON object (empty, malformed, or
/// a non-object top level). A valid object is normalised so the three fields
/// the frontend relies on always exist with the right types.
fn parse_claims(raw: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(mut map)) => Some(normalize(&mut map)),
        _ => None,
    }
}

/// Fill in missing fields and coerce wrong-typed fields so the response shape
/// is stable for the frontend. Unknown extra fields are preserved as-is.
fn normalize(map: &mut Map<String, Value>) -> Value {
    if !map.get("providers").is_some_and(Value::is_array) {
        map.insert("providers".to_string(), json!([]));
    }
    if !map.get("tierLabels").is_some_and(Value::is_object) {
        map.insert("tierLabels".to_string(), json!({}));
    }
    if !map.get("apex").is_some_and(Value::is_object) {
        map.insert("apex".to_string(), json!({}));
    }
    Value::Object(map.clone())
}

/// Directory ancestors of `start`, including `start` itself.
fn ancestors(start: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut current = Some(start);
    while let Some(path) = current {
        out.push(path.to_path_buf());
        current = path.parent();
    }
    out
}

/// Build the ordered list of candidate paths.
///
/// 1. `PHOENIX_QUOTA_CLAIMS_FILE` when set.
/// 2. `config/catalogs/quota-claims.json` relative to each ancestor of the
///    running executable and of `CARGO_MANIFEST_DIR` (repo-root discovery).
/// 3. The same path relative to the current working directory.
fn candidate_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();

    if let Ok(value) = std::env::var(FILE_ENV) {
        let value = value.trim();
        if !value.is_empty() {
            out.push(PathBuf::from(value));
        }
    }

    let relative = Path::new(RELATIVE_PATH);
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            starts.push(parent.to_path_buf());
        }
    }
    starts.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));

    for start in &starts {
        for ancestor in ancestors(start) {
            out.push(ancestor.join(relative));
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        out.push(cwd.join(relative));
    }

    out
}

/// First candidate that actually exists on disk.
fn resolve_file_path() -> Option<PathBuf> {
    candidate_paths().into_iter().find(|path| path.is_file())
}

/// Load (once) and return the parsed catalog.
fn claims() -> &'static Value {
    CLAIMS.get_or_init(|| {
        let Some(path) = resolve_file_path() else {
            tracing::warn!(
                target: "phoenix_api::quota_claims",
                path = RELATIVE_PATH,
                "quota-claims catalog not found; serving an empty response"
            );
            return empty_response();
        };

        match std::fs::read_to_string(&path) {
            Ok(raw) => parse_claims(&raw).unwrap_or_else(|| {
                tracing::warn!(
                    target: "phoenix_api::quota_claims",
                    path = %path.display(),
                    "quota-claims catalog is invalid JSON; serving an empty response"
                );
                empty_response()
            }),
            Err(error) => {
                tracing::warn!(
                    target: "phoenix_api::quota_claims",
                    path = %path.display(),
                    error = %error,
                    "could not read quota-claims catalog; serving an empty response"
                );
                empty_response()
            }
        }
    })
}

pub fn router() -> Router<AppState> {
    Router::new().route("/api/models/providers/quota-claims", get(get_quota_claims))
}

async fn get_quota_claims() -> Json<Value> {
    Json(claims().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_invalid_file_falls_back_to_empty_response() {
        for raw in ["", "not json", "[1, 2, 3]", "null", "42"] {
            assert_eq!(parse_claims(raw), None, "input: {raw:?}");
        }
        assert_eq!(
            empty_response(),
            json!({"providers": [], "tierLabels": {}, "apex": {}})
        );
    }

    #[test]
    fn happy_path_parses_and_degrades_missing_fields() {
        let raw = r#"{
            "providers": [{"id": "google", "label": "Google Gemini"}],
            "tierLabels": {"recurring_free": "Recurring $0 free tier"}
        }"#;
        let parsed = parse_claims(raw).expect("a JSON object must parse");
        assert_eq!(parsed["providers"][0]["id"], "google");
        assert_eq!(
            parsed["tierLabels"]["recurring_free"],
            "Recurring $0 free tier"
        );
        // `apex` was absent in the source and is filled with an empty object.
        assert_eq!(parsed["apex"], json!({}));

        // Wrong-typed fields are coerced to the stable empty shape.
        let coerced = parse_claims(r#"{"providers": "oops", "apex": 7}"#).unwrap();
        assert_eq!(coerced["providers"], json!([]));
        assert_eq!(coerced["tierLabels"], json!({}));
        assert_eq!(coerced["apex"], json!({}));
    }
}
