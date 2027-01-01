use base64::Engine as _;
use serde_json::Value;

use crate::utils_inner::diagnostics::now_ms;

use crate::providers::openai_codex_responses::websocket::OPENAI_BETA_RESPONSES_WEBSOCKETS;

pub(crate) const DEFAULT_CODEX_BASE_URL: &str = "https://chatgpt.com/backend-api";
pub(crate) const JWT_CLAIM_PATH: &str = "https://api.openai.com/auth";

pub(crate) fn resolve_codex_url(base_url: &str) -> String {
    let raw = if base_url.trim().is_empty() {
        DEFAULT_CODEX_BASE_URL
    } else {
        base_url.trim()
    };
    let normalized = raw.trim_end_matches('/');
    if normalized.ends_with("/codex/responses") {
        normalized.to_string()
    } else if normalized.ends_with("/codex") {
        format!("{normalized}/responses")
    } else {
        format!("{normalized}/codex/responses")
    }
}

pub(crate) fn resolve_codex_websocket_url(base_url: &str) -> String {
    resolve_codex_url(base_url)
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1)
}

pub(crate) fn extract_account_id(token: &str) -> Result<String, String> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err("Invalid token".to_string());
    }
    let encoded_payload = parts.get(1).ok_or_else(|| "Invalid token".to_string())?;
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded_payload)
        .map_err(|_| "Invalid token".to_string())?;
    let payload: Value =
        serde_json::from_slice(&payload).map_err(|_| "Invalid token".to_string())?;
    let account_id = payload
        .get(JWT_CLAIM_PATH)
        .and_then(|claims| claims.get("chatgpt_account_id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "No account ID in token".to_string())?;
    Ok(account_id.to_string())
}

pub(crate) fn create_codex_request_id() -> String {
    format!(
        "codex_{}_{}",
        now_ms(),
        crate::utils_inner::hash::short_hash(&format!("{}", std::process::id()))
            .chars()
            .take(8)
            .collect::<String>()
    )
}

fn configured_headers(
    model_headers: Option<&std::collections::BTreeMap<String, String>>,
    additional_headers: Option<&std::collections::HashMap<String, String>>,
) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    crate::providers::merge_header_overrides(
        &mut headers,
        model_headers
            .iter()
            .flat_map(|headers| headers.iter())
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    crate::providers::merge_header_overrides(
        &mut headers,
        additional_headers
            .iter()
            .flat_map(|headers| headers.iter())
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    headers
}

pub(crate) fn build_sse_headers(
    model_headers: Option<&std::collections::BTreeMap<String, String>>,
    additional_headers: Option<&std::collections::HashMap<String, String>>,
    account_id: &str,
    token: &str,
    session_id: Option<&str>,
) -> Vec<(String, String)> {
    let mut headers = configured_headers(model_headers, additional_headers);
    let authorization = format!("Bearer {token}");
    let user_agent = platform_user_agent();
    crate::providers::merge_header_overrides(
        &mut headers,
        [
            ("Authorization", authorization.as_str()),
            ("chatgpt-account-id", account_id),
            ("originator", "pi"),
            ("User-Agent", user_agent.as_str()),
            ("OpenAI-Beta", "responses=experimental"),
            ("accept", "text/event-stream"),
            ("content-type", "application/json"),
        ],
    );
    if let Some(session_id) = session_id {
        crate::providers::merge_header_overrides(
            &mut headers,
            [
                ("session_id", session_id),
                ("x-client-request-id", session_id),
            ],
        );
    }
    headers
}

pub(crate) fn build_websocket_headers(
    model_headers: Option<&std::collections::BTreeMap<String, String>>,
    additional_headers: Option<&std::collections::HashMap<String, String>>,
    account_id: &str,
    token: &str,
    request_id: &str,
) -> Vec<(String, String)> {
    let mut headers = configured_headers(model_headers, additional_headers);
    let authorization = format!("Bearer {token}");
    let user_agent = platform_user_agent();
    crate::providers::merge_header_overrides(
        &mut headers,
        [
            ("Authorization", authorization.as_str()),
            ("chatgpt-account-id", account_id),
            ("originator", "pi"),
            ("User-Agent", user_agent.as_str()),
            ("OpenAI-Beta", OPENAI_BETA_RESPONSES_WEBSOCKETS),
            ("x-client-request-id", request_id),
            ("session_id", request_id),
        ],
    );
    headers
}

fn platform_user_agent() -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    format!("pi ({os}; {arch})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_codex_urls() {
        assert_eq!(
            resolve_codex_url(""),
            "https://chatgpt.com/backend-api/codex/responses"
        );
        assert_eq!(
            resolve_codex_url("https://example.com"),
            "https://example.com/codex/responses"
        );
        assert_eq!(
            resolve_codex_url("https://example.com/codex/"),
            "https://example.com/codex/responses"
        );
        assert_eq!(
            resolve_codex_url("https://example.com/codex/responses"),
            "https://example.com/codex/responses"
        );
    }

    #[test]
    fn resolves_websocket_urls() {
        assert_eq!(
            resolve_codex_websocket_url("https://example.com/codex"),
            "wss://example.com/codex/responses"
        );
        assert_eq!(
            resolve_codex_websocket_url("http://example.com/codex"),
            "ws://example.com/codex/responses"
        );
        assert_eq!(
            resolve_codex_websocket_url("https://example.com"),
            "wss://example.com/codex/responses"
        );
    }

    #[test]
    fn extracts_account_id_from_jwt() {
        use base64::Engine as _;
        fn b64(json: &str) -> String {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json)
        }
        let payload = format!("{{\"{JWT_CLAIM_PATH}\":{{\"chatgpt_account_id\":\"acct-123\"}}}}");
        let token = format!("header.{}.signature", b64(&payload));
        assert_eq!(extract_account_id(&token).unwrap(), "acct-123");

        let bad = format!("header.{}.signature", b64("{}"));
        assert!(extract_account_id(&bad).is_err());
        assert!(extract_account_id("not-a-jwt").is_err());
    }

    #[test]
    fn builds_expected_headers() {
        let headers = build_sse_headers(None, None, "acct", "tok", Some("sess-1"));
        let get = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| key == name)
                .map_or("", |(_, value)| value.as_str())
        };
        assert_eq!(get("Authorization"), "Bearer tok");
        assert_eq!(get("chatgpt-account-id"), "acct");
        assert_eq!(get("originator"), "pi");
        assert_eq!(get("OpenAI-Beta"), "responses=experimental");
        assert_eq!(get("accept"), "text/event-stream");
        assert_eq!(get("content-type"), "application/json");
        assert_eq!(get("session_id"), "sess-1");
        assert_eq!(get("x-client-request-id"), "sess-1");
    }

    #[test]
    fn websocket_headers_use_websockets_beta() {
        let headers = build_websocket_headers(None, None, "acct", "tok", "req-1");
        let get = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| key == name)
                .map_or("", |(_, value)| value.as_str())
        };
        assert_eq!(get("OpenAI-Beta"), OPENAI_BETA_RESPONSES_WEBSOCKETS);
        assert_eq!(get("session_id"), "req-1");
        assert!(!headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("accept")));
    }
}
