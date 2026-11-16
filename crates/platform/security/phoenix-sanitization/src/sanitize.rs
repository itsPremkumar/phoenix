use std::sync::OnceLock;

use icu_properties::CodePointSetData;
use icu_properties::props::{
    BidiControl, DefaultIgnorableCodePoint, EmojiModifier, ExtendedPictographic, VariationSelector,
};
use regex::Regex;
use serde_json::Value;

use crate::redact::redact_secrets;

pub fn strip_ansi_into(s: &str, out: &mut String) {
    strip_ansi_impl(s, out, false);
}

#[must_use]
pub fn sanitize_stream_chunk(chunk: &str) -> String {
    chunk
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect()
}

#[must_use]
pub fn is_bidi_control(ch: char) -> bool {
    !ch.is_ascii() && CodePointSetData::new::<BidiControl>().contains(ch)
}

#[must_use]
pub fn hidden_chars(text: &str) -> Vec<(usize, char)> {
    let pictographic = CodePointSetData::new::<ExtendedPictographic>();
    let modifier = CodePointSetData::new::<EmojiModifier>();
    let selector = CodePointSetData::new::<VariationSelector>();
    let ignorable = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    let is_tag = |ch: char| matches!(ch, '\u{e0020}'..='\u{e007f}');
    let chars: Vec<char> = text.chars().collect();
    let mut hidden = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if matches!(ch, '\t' | '\n' | '\r' | ' '..='~') {
            index += 1;
            continue;
        }
        let previous = index.checked_sub(1).map(|at| chars[at]);
        let next = chars.get(index + 1).copied();
        if is_tag(ch) {
            let end = chars[index..]
                .iter()
                .position(|&ch| !is_tag(ch))
                .map_or(chars.len(), |len| index + len);
            let run = &chars[index..end];
            let flag = previous == Some('\u{1f3f4}')
                && run.len() > 1
                && run.last() == Some(&'\u{e007f}')
                && run[..run.len() - 1]
                    .iter()
                    .all(|ch| matches!(ch, '\u{e0030}'..='\u{e0039}' | '\u{e0061}'..='\u{e007a}'));
            if !flag {
                hidden.extend((index..end).map(|at| (at, chars[at])));
            }
            index = end;
            continue;
        }
        let visible = if ch == '\u{200d}' {
            previous.is_some_and(|p| {
                pictographic.contains(p) || modifier.contains(p) || p == '\u{fe0f}'
            }) && next.is_some_and(|n| pictographic.contains(n))
        } else if selector.contains(ch) {
            previous.is_some_and(|p| {
                !p.is_ascii() && !p.is_whitespace() && !p.is_control() && !ignorable.contains(p)
            }) || (ch == '\u{fe0f}'
                && previous.is_some_and(|p| matches!(p, '0'..='9' | '#' | '*'))
                && next == Some('\u{20e3}'))
        } else {
            !(ch.is_control()
                || matches!(ch, '\u{2028}' | '\u{2029}')
                || is_bidi_control(ch)
                || ignorable.contains(ch))
        };
        if !visible {
            hidden.push((index, ch));
        }
        index += 1;
    }
    hidden
}

pub fn strip_ansi_keep_sgr_into(s: &str, out: &mut String) {
    strip_ansi_impl(s, out, true);
}

pub fn utf8_seq_len(lead: u8) -> usize {
    if lead < 0xc0 {
        1
    } else if lead < 0xe0 {
        2
    } else if lead < 0xf0 {
        3
    } else {
        4
    }
}

fn strip_ansi_impl(s: &str, out: &mut String, keep_sgr: bool) {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            match next {
                b'[' => {
                    let mut j = i + 2;
                    let mut final_byte = 0u8;
                    while j < bytes.len() {
                        let b = bytes[j];
                        if (0x40..=0x7e).contains(&b) {
                            final_byte = b;
                            j += 1;
                            break;
                        }
                        j += 1;
                    }
                    if keep_sgr
                        && final_byte == b'm'
                        && let Ok(seq) = std::str::from_utf8(&bytes[i..j])
                    {
                        out.push_str(seq);
                    }
                    i = j;
                    continue;
                }
                b']' | b'P' | b'X' | b'^' | b'_' => {
                    let mut j = i + 2;
                    while j < bytes.len() {
                        if bytes[j] == 0x07 {
                            j += 1;
                            break;
                        }
                        if bytes[j] == 0x1b && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
                            j += 2;
                            break;
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
                _ => {
                    i += 2;
                    continue;
                }
            }
        }
        let b = bytes[i];
        if b < 0x80 {
            if b < 0x20 && b != b'\n' && b != b'\r' && b != b'\t' {
                i += 1;
                continue;
            }
            out.push(b as char);
            i += 1;
        } else {
            let len = utf8_seq_len(b);
            let end = (i + len).min(bytes.len());
            if let Ok(chunk) = std::str::from_utf8(&bytes[i..end]) {
                out.push_str(chunk);
            }
            i = end;
        }
    }
}

pub fn redact_url_for_display(url: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(url) else {
        return url.to_string();
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        let _ = parsed.set_username("***");
        let _ = parsed.set_password(Some("***"));
    }
    if parsed.query().is_none() {
        return parsed.to_string();
    }
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(key, value)| {
            let value = if is_sensitive_url_query_key(&key) {
                "***".to_string()
            } else {
                value.into_owned()
            };
            (key.into_owned(), value)
        })
        .collect();
    parsed.set_query(None);
    let mut query = parsed.query_pairs_mut();
    for (key, value) in pairs {
        query.append_pair(&key, &value);
    }
    drop(query);
    parsed.to_string()
}

fn is_sensitive_url_query_key(key: &str) -> bool {
    is_sensitive_key_name(key)
}

pub fn is_internal_role(role: &str) -> bool {
    matches!(
        role.trim().to_ascii_lowercase().as_str(),
        "system" | "developer" | "internal"
    )
}

const SENSITIVE_KEY_NAMES: &[&str] = &[
    "access_key",
    "access_token",
    "api_key",
    "api_keys",
    "apikey",
    "auth_token",
    "authorization",
    "bearer",
    "client_secret",
    "cookie",
    "credential",
    "credentials",
    "id_token",
    "passwd",
    "password",
    "passwords",
    "private_key",
    "proxy_authorization",
    "refresh_token",
    "secret",
    "secrets",
    "session_key",
    "set_cookie",
    "sas",
    "token",
    "tokens",
];

#[must_use]
pub fn normalize_key(key: &str) -> String {
    crate::redact::normalize_sensitive_key(key)
}

fn key_spellings(key: &str) -> [String; 2] {
    [normalize_key(key), normalize_key(&key.to_ascii_lowercase())]
}

#[must_use]
pub fn is_sensitive_key_name(key: &str) -> bool {
    key_spellings(key).iter().any(|normalized| {
        SENSITIVE_KEY_NAMES.contains(&normalized.as_str())
            || ["_authorization", "_cookie", "_passwd", "_password", "_secret", "_token"]
                .iter().any(|suffix| normalized.ends_with(suffix))
            || (normalized.ends_with("_key")
                && !matches!(normalized.as_str(), "public_key" | "endpoint_key"))
    })
}

#[must_use]
pub fn is_sensitive_key(key: &str) -> bool {
    is_sensitive_key_name(key)
        || key_spellings(key).iter().any(|normalized| {
            [
                "api_key",
                "apikey",
                "secret",
                "token",
                "password",
                "passwd",
                "authorization",
                "access_key",
                "client_secret",
                "private_key",
                "cookie",
                "session_key",
            ]
            .iter()
            .any(|hint| normalized.contains(hint))
        })
}

pub fn sanitize_text(input: &str) -> String {
    let mut visible = String::with_capacity(input.len());
    strip_ansi_into(input, &mut visible);
    let visible = visible.replace("\r\n", "\n").replace('\r', "\n");
    let visible: String = visible
        .chars()
        .filter(|ch| *ch == '\n' || *ch == '\t' || !ch.is_control())
        .collect();
    let private_keys = private_key_regex().replace_all(&visible, "[redacted private key]");
    let bearer = bearer_regex().replace_all(&private_keys, "Bearer [redacted]");
    let jwt = jwt_regex().replace_all(&bearer, "[redacted token]");
    let urls = url_regex().replace_all(&jwt, |captures: &regex::Captures<'_>| {
        redact_url_match(captures.get(0).map_or("", |value| value.as_str()))
    });
    redact_secrets(&urls)
}

#[must_use]
pub fn contains_secret(input: &str) -> bool {
    let mut visible = String::with_capacity(input.len());
    strip_ansi_into(input, &mut visible);
    private_key_regex().is_match(&visible)
        || bearer_regex().is_match(&visible)
        || jwt_regex().is_match(&visible)
        || redact_secrets(&visible) != visible
        || url_regex().find_iter(&visible).any(|matched| {
            let raw = matched.as_str().trim_end_matches(['.', ',', ';', '!']);
            url::Url::parse(raw).is_ok_and(|url| {
                !url.username().is_empty()
                    || url.password().is_some()
                    || url
                        .query_pairs()
                        .any(|(key, _)| is_sensitive_url_query_key(&key))
            })
        })
}

pub fn redact_json(value: &mut Value, key: Option<&str>) {
    if key.is_some_and(is_sensitive_key) {
        *value = Value::String("[redacted]".to_string());
        return;
    }
    match value {
        Value::String(text) => *text = sanitize_text(text),
        Value::Array(items) => {
            for item in items {
                redact_json(item, None);
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                redact_json(value, Some(key));
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

pub fn inline_text(input: &str) -> String {
    sanitize_text(input)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('`', "'")
}

fn redact_url_match(raw: &str) -> String {
    let trimmed = raw.trim_end_matches(['.', ',', ';', '!']);
    let suffix = &raw[trimmed.len()..];
    format!("{}{}", redact_url_for_display(trimmed), suffix)
}

fn private_key_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?is)-----BEGIN [^-\r\n]*PRIVATE KEY-----.*?-----END [^-\r\n]*PRIVATE KEY-----",
        )
        .expect("private-key redaction regex")
    })
}

fn bearer_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\bbearer\s+[a-z0-9._~+/=-]{6,}").expect("bearer redaction regex")
    })
}

fn jwt_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\beyJ[a-zA-Z0-9_-]{5,}\.[a-zA-Z0-9_-]{5,}(?:\.[a-zA-Z0-9_-]{5,})?\b")
            .expect("JWT redaction regex")
    })
}

fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"https?://[^\s<>\"'`\]\[\)\(\}\{]+"#).expect("URL redaction regex")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_vocabulary_redacts_camel_case_and_keeps_safe_key_names() {
        for key in [
            "accessToken",
            "clientSecret",
            "privateKey",
            "refreshToken",
            "APIKey",
            "X-API-Key",
            "sessionKey",
            "oauth2Token",
            "aUtHoRiZaTiOn",
            "Ocp-Apim-Subscription-Key",
            "Set-Cookie",
            "sas",
        ] {
            assert!(is_sensitive_key_name(key), "{key}");
            let mut value = serde_json::json!({key: "s10-synthetic-value"});
            redact_json(&mut value, None);
            assert!(!value.to_string().contains("s10-synthetic-value"), "{key}");
        }
        for key in [
            "max_tokens",
            "token_budget",
            "maxTokens",
            "api_key_source",
            "authMode",
            "publicKey",
            "endpoint_key",
            "monkey",
        ] {
            assert!(!is_sensitive_key_name(key), "{key}");
        }
        assert_eq!(normalize_key("APIKey"), "api_key");
    }

    #[test]
    fn shared_secret_detection_preserves_formatting_only_config_values() {
        for safe in [
            "https://api.example.com",
            "https://api.example.com/v1?team=core",
            "https://api.example.com/?tokenBudget=5",
            "normal text",
            "max tokens = 8192",
            "tokenCount = 4",
        ] {
            assert!(!contains_secret(safe), "safe value classified as secret");
        }
        for secret in [
            "clientSecret=opaque-value",
            "https://alice:opaque-value@example.com",
            "https://example.com/?privateKey=opaque-value",
            "https://example.com/?sas=opaque-value",
        ] {
            assert!(contains_secret(secret), "credential not classified");
        }
        assert_ne!(
            sanitize_text("https://api.example.com"),
            "https://api.example.com"
        );
    }

    #[test]
    fn strip_ansi_removes_control_sequences_but_keeps_text() {
        let mut out = String::new();
        strip_ansi_into("a\u{1b}[31mred\u{1b}[0m b", &mut out);
        assert_eq!(out, "ared b");
    }

    #[test]
    fn url_redaction_masks_userinfo_and_sensitive_query_values() {
        assert_eq!(
            redact_url_for_display(
                "https://alice:password@example.com/path?token=very-secret&ok=1"
            ),
            "https://***:***@example.com/path?token=***&ok=1"
        );
    }

    #[test]
    fn sensitive_keys_normalize_separators_and_quotes() {
        assert!(is_sensitive_key("API-KEY"));
        assert!(is_sensitive_key("\"client secret\""));
        assert!(!is_sensitive_key("monkey"));
    }

    #[test]
    fn sanitize_text_redacts_private_keys_bearer_and_jwt() {
        let begin = ["-----BEGIN RSA", " PRIVATE KEY-----"].concat();
        let end = ["-----END RSA", " PRIVATE KEY-----"].concat();
        let bearer = format!("{} abcdefghijklmnop", "Bearer");
        let opaque = ["sk-", "abcdef1234567890"].concat();
        let text = format!("{begin}\nMII\n{end}\nAuthorization: {bearer}\n{opaque}");

        let out = sanitize_text(&text);
        assert!(!out.contains("MII"), "{out}");
        assert!(!out.contains("abcdefghijklmnop"), "{out}");
        assert!(out.contains("[redacted]"), "{out}");
    }
}
