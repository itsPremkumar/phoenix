//! The browser URL policy.
//!
//! Ported from Hermes Agent's `tools/browser_url_policy.py` (MIT, © 2026 Nous
//! Research). Every navigation is checked against ordered floors before the
//! browser touches it:
//!
//! 1. **Cloud metadata endpoints are unconditionally blocked** — the IMDS
//!    addresses answer with host credentials to anyone who asks, so reaching
//!    one through any browser is an exfiltration path, not a feature.
//! 2. **Private and internal addresses are blocked** unless the operator
//!    explicitly allows them (`[tools] browser_allow_private_urls`).
//! 3. **Secrets must not ride in URLs** — a credential-looking `token=`/
//!    `key=` query parameter is refused, including percent-encoded forms.
//!
//! Phoenix checks the host by its literal spelling (the same posture as the
//! `web_extract` guard); a DNS-resolution oracle is deliberately not part of
//! this layer.

/// Host suffixes that name an operator's own network, not the public web.
const PRIVATE_HOST_SUFFIXES: [&str; 4] = [".localhost", ".local", ".lan", ".internal"];

/// The cloud metadata endpoints: an unconditional floor.
const METADATA_HOSTS: [&str; 3] = [
    "169.254.169.254",
    "metadata.google.internal",
    "metadata.goog",
];

/// The credential-bearing query parameter names that must never ride a URL.
const SECRET_PARAM_NAMES: [&str; 10] = [
    "token",
    "api_key",
    "apikey",
    "access_token",
    "secret",
    "password",
    "signature",
    "sessionid",
    "auth",
    "credential",
];

/// Why a URL was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlPolicyError {
    pub message: String,
    /// The floor that refused the URL, for audits.
    pub rule: &'static str,
}

impl UrlPolicyError {
    fn new(rule: &'static str, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            rule,
        }
    }
}

/// Whether a host literal is a private or internal address: loopback, the
/// RFC1918/ULA/link-local ranges, the CGNAT block, the `localhost` names, and
/// the operator's own network suffixes.
pub fn host_is_private(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" {
        return true;
    }
    if PRIVATE_HOST_SUFFIXES
        .iter()
        .any(|suffix| lower.ends_with(suffix))
    {
        return true;
    }
    let address = lower.trim_start_matches('[').trim_end_matches(']');
    // IPv6 literals: loopback and unique-local prefixes.
    if address.contains(':') {
        if address == "::1" || address.starts_with("fc") || address.starts_with("fd") {
            return true;
        }
        if let Some(head) = address.split(':').next() {
            if head.parse::<u16>().is_ok() {
                // An embedded IPv4 form such as ::ffff:10.0.0.1.
                if let Some(tail) = address.rsplit(':').next() {
                    if ipv4_is_private(tail) {
                        return true;
                    }
                }
                let _ = head;
            }
        }
        return false;
    }
    ipv4_is_private(address)
}

fn ipv4_is_private(host: &str) -> bool {
    let octets: Vec<u32> = host
        .split('.')
        .filter_map(|part| part.parse::<u32>().ok())
        .collect();
    if octets.len() == 4 {
        let [a, b, _, _] = [octets[0], octets[1], octets[2], octets[3]];
        return matches!(a, 0 | 10 | 127)
            || (a == 100 && (64..=127).contains(&b)) // CGNAT 100.64.0.0/10
            || (a == 169 && b == 254) // link-local, including the metadata IP
            || (a == 172 && (16..=31).contains(&b))
            || (a == 192 && b == 168);
    }
    false
}

/// Whether a URL targets a cloud metadata endpoint. This floor is
/// unconditional: no operator override turns it off.
pub fn url_targets_metadata(url: &str) -> bool {
    host_of(url).is_some_and(|host| {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        METADATA_HOSTS.contains(&host.as_str())
            // The metadata IP in any octet-zero form.
            || host.starts_with("169.254.169.254")
    })
}

/// Whether the URL carries what looks like a credential in its query string.
/// Both the raw and the percent-decoded spellings are scanned, so a `%2D`
/// cannot smuggle a key past the check.
pub fn url_carries_secret(url: &str) -> bool {
    let query = url.split_once('?').map(|(_, query)| query).unwrap_or("");
    if query.is_empty() {
        return false;
    }
    for pair in query.split(['&', ';']) {
        let key = pair.split('=').next().unwrap_or_default();
        let decoded = percent_decode(&key.to_ascii_lowercase());
        let name = decoded.trim();
        if SECRET_PARAM_NAMES.contains(&name) {
            return true;
        }
    }
    false
}

/// The ordered floors. `None` means the URL is safe to open; `Some` carries the
/// refusal the caller shows. `allow_private` lifts only the private-address
/// floor — never the metadata floor.
pub fn evaluate_url_safety(url: &str, allow_private: bool) -> Option<UrlPolicyError> {
    if url_targets_metadata(url) {
        return Some(UrlPolicyError::new(
            "metadata",
            "Blocked: URL targets a cloud metadata endpoint",
        ));
    }
    if url::Url::parse(url)
        .ok()
        .is_some_and(|parsed| !parsed.username().is_empty() || parsed.password().is_some())
    {
        return Some(UrlPolicyError::new(
            "userinfo",
            "Blocked: URL contains embedded credentials. Credentials must not be sent in URLs.",
        ));
    }
    if !allow_private {
        if let Some(host) = host_of(url) {
            if host_is_private(&host) {
                return Some(UrlPolicyError::new(
                    "private",
                    "Blocked: URL targets a private or internal address",
                ));
            }
        }
    }
    if url_carries_secret(url) {
        return Some(UrlPolicyError::new(
            "secret",
            "Blocked: URL contains what appears to be an API key or token. Secrets must not be \
             sent in URLs.",
        ));
    }
    None
}

/// Extract the canonical host from an http(s) URL.
///
/// Use the URL parser instead of splitting the authority ourselves: WHATWG URL
/// parsing canonicalizes legacy IPv4 spellings (for example `127.1` and
/// `0x7f000001`) to their dotted form before private-address policy is applied.
fn host_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    parsed.host_str().map(|host| {
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned()
    })
}

/// A minimal percent-decoder, enough to see through `%2D`-style smuggling in
/// parameter names.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                decoded.push(byte);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_hosts_are_recognised_in_every_spelling() {
        for host in [
            "localhost",
            "app.localhost",
            "printer.lan",
            "wiki.internal",
            "nas.local",
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.16.0.1",
            "172.31.255.255",
            "169.254.7.7",
            "100.64.0.1",
            "100.127.255.255",
            "0.0.0.0",
            "::1",
            "[::1]",
            "fd00::1",
            "fc84:1234::1",
        ] {
            assert!(host_is_private(host), "{host} should be private");
        }
        for host in [
            "example.com",
            "api.openai.com",
            "8.8.8.8",
            "172.32.0.1",
            "100.128.0.1",
            "2001:db8::1",
            "[2001:db8::1]:8443",
        ] {
            assert!(!host_is_private(host), "{host} should be public");
        }
    }

    #[test]
    fn legacy_ipv4_spellings_cannot_bypass_private_address_blocking() {
        for url in [
            "http://127.1/",
            "http://0177.0.0.1/",
            "http://0x7f000001/",
            "http://2130706433/",
            "http://0x7f.1/",
        ] {
            let refusal = evaluate_url_safety(url, false)
                .unwrap_or_else(|| panic!("{url} should resolve to a blocked loopback host"));
            assert_eq!(refusal.rule, "private", "{url}");
        }
    }

    #[test]
    fn embedded_url_credentials_are_refused() {
        let refusal = evaluate_url_safety("https://agent:secret@example.com/path", false)
            .expect("credentials embedded in URLs must be refused");

        assert_eq!(refusal.rule, "userinfo");
        assert!(!refusal.message.contains("secret"));
    }

    #[test]
    fn the_metadata_floor_is_unconditional() {
        for url in [
            "http://169.254.169.254/latest/meta-data",
            "http://metadata.google.internal/computeMetadata/v1",
        ] {
            let error = evaluate_url_safety(url, true)
                .expect("metadata is blocked even with private addresses allowed");
            assert_eq!(error.rule, "metadata");
            assert_eq!(
                error.message,
                "Blocked: URL targets a cloud metadata endpoint"
            );
        }
    }

    #[test]
    fn private_addresses_block_unless_the_operator_allows_them() {
        let url = "http://192.168.1.10:8080/admin";
        let error =
            evaluate_url_safety(url, false).expect("a private address is blocked by default");
        assert_eq!(error.rule, "private");
        assert!(evaluate_url_safety(url, true).is_none());
        let public = evaluate_url_safety("https://example.com/path", false);
        assert!(public.is_none());
    }

    #[test]
    fn credential_named_parameters_are_refused_raw_or_encoded() {
        for url in [
            "https://example.com/fetch?token=abc123",
            "https://example.com/fetch?%74oken=abc123",
            "https://example.com/fetch?api_key=k",
            "https://example.com/fetch?x=1&signature=s",
        ] {
            let error = evaluate_url_safety(url, false).expect("a secret in the URL is refused");
            assert_eq!(error.rule, "secret");
        }
        // A credential-named empty parameter is still a secret riding a URL;
        // ordinary parameters are not.
        assert!(evaluate_url_safety("https://example.com/fetch?token=", false).is_some());
        assert!(evaluate_url_safety("https://example.com/fetch?q=hello", false).is_none());
    }

    #[test]
    fn hosts_extract_from_urls_with_ports_users_and_paths() {
        assert_eq!(
            host_of("https://example.com/a?b=1").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            host_of("http://user:pass@10.0.0.5:9000/x").as_deref(),
            Some("10.0.0.5")
        );
        assert_eq!(host_of("http://[::1]:8080/x").as_deref(), Some("::1"));
        assert_eq!(host_of("data:text/html,hi"), None);
        assert_eq!(host_of("ftp://example.com"), None);
    }
}
