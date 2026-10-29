//! Outbound peer delivery.
//!
//! Alpha ships an HTTP-first transport with an optional WebSocket retry. Phoenix does the
//! same HTTP plane here, and adds two things Alpha does not have:
//!
//! * every attempt is *classified* (retryable vs terminal) and reported back, so a caller
//!   can journal why a delivery failed instead of recording a bare `failed`;
//! * the outcome is one of `delivered`, `failed`, `not_attempted`. There is no optimistic
//!   "delivered" - a receipt is only ever written from a real HTTP result.
//!
//! The shared bearer is presented as `X-Alpha-Peer-Token` with the Alpha media type, so a
//! Phoenix installation is a drop-in peer for an Alpha installation (and vice versa).

use phoenix_storage::peers::NETWORK_OWNER;
use phoenix_storage::PeerRepository;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;

/// Alpha's peer media type. Not `application/json`: Alpha rejects the plain one.
pub(crate) const PEER_MEDIA_TYPE: &str = "application/alpha-a2a+json";
/// Alpha's per-envelope bound.
pub(crate) const MAX_ENVELOPE_BYTES: usize = 256 * 1024;
/// The inbound path every Alpha-compatible peer serves.
pub(crate) const INBOUND_PATH: &str = "/api/peer-network/inbound/messages";

const MAX_ATTEMPTS: u32 = 3;
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(5);
/// Deterministic backoff; no jitter, because a peer network is small and reproducible
/// timing makes a delivery failure explainable from the journal alone.
const BACKOFF_MS: [u64; 2] = [250, 750];

/// Hosts that must never be dialled: they answer with instance credentials.
const BLOCKED_HOSTS: [&str; 4] = [
    "169.254.169.254",
    "metadata.google.internal",
    "metadata.goog",
    "instance-data",
];

/// What happened to one outbound message.
#[derive(Debug, Clone)]
pub(crate) struct DeliveryOutcome {
    /// `delivered`, `failed`, or `not_attempted`.
    pub state: &'static str,
    pub attempts: u32,
    pub latency_ms: u128,
    /// Secret-free explanation, safe to persist and to return.
    pub detail: String,
}

impl DeliveryOutcome {
    fn skipped(detail: impl Into<String>) -> Self {
        Self { state: "not_attempted", attempts: 0, latency_ms: 0, detail: detail.into() }
    }

    fn failed(attempts: u32, latency_ms: u128, detail: impl Into<String>) -> Self {
        Self { state: "failed", attempts, latency_ms, detail: detail.into() }
    }

    /// Whether a receipt should be written for this outcome. `not_attempted` writes none:
    /// there is no delivery event to describe.
    pub(crate) fn receipt_state(&self) -> Option<&'static str> {
        match self.state {
            "delivered" => Some("delivered"),
            "failed" => Some("failed"),
            _ => None,
        }
    }
}

/// Build the inbound URL for a peer base address, keeping any path prefix.
///
/// Rejects anything that could be used to smuggle credentials or reach an instance
/// metadata service, mirroring Alpha's endpoint validation.
pub(crate) fn peer_inbound_url(base: &str) -> Result<String, String> {
    let trimmed = base.trim();
    if trimmed.is_empty() {
        return Err("the peer has no address".into());
    }
    let parsed = Url::parse(trimmed).map_err(|error| format!("peer address is not a URL: {error}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("peer address scheme `{}` is not http or https", parsed.scheme()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("a peer address must not embed credentials".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "the peer address has no host".to_string())?
        .to_ascii_lowercase();
    if BLOCKED_HOSTS.iter().any(|blocked| host == *blocked) {
        return Err("the peer address points at an instance metadata host".into());
    }
    let prefix = parsed.path().trim_end_matches('/');
    Ok(format!(
        "{}://{}{prefix}{INBOUND_PATH}",
        parsed.scheme(),
        parsed
            .host_str()
            .map(|host| match parsed.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_string(),
            })
            .unwrap_or_default()
    ))
}

/// Resolve the address this installation should dial for a paired peer.
async fn peer_address(repository: &Arc<dyn PeerRepository>, peer_id: &str) -> Result<String, String> {
    let identities = repository
        .list_peer_identities(500)
        .await
        .map_err(|error| format!("peer identities are unavailable: {}", error.public_message()))?;
    let row = identities
        .into_iter()
        .find(|row| row.id == peer_id)
        .ok_or_else(|| format!("no peer identity is stored for `{peer_id}`"))?;
    let addresses: Vec<String> = serde_json::from_str(&row.addresses).unwrap_or_default();
    addresses
        .into_iter()
        .find(|address| address.starts_with("http://") || address.starts_with("https://"))
        .ok_or_else(|| format!("peer `{peer_id}` has no http address"))
}

/// The local installation's published agent id.
///
/// A peer authenticates the bearer and then requires the envelope's `sender_id` to equal
/// the peer id it has on file for us. That id is our installation identity, never a
/// per-user workspace owner, so it is resolved from the identity row that carries an
/// `agent_id` (remote rows deliberately leave it unset).
async fn local_agent_id(repository: &Arc<dyn PeerRepository>) -> Result<String, String> {
    let identities = repository
        .list_peer_identities(500)
        .await
        .map_err(|error| format!("peer identities are unavailable: {}", error.public_message()))?;
    identities
        .into_iter()
        .find_map(|row| row.agent_id.filter(|id| !id.trim().is_empty()))
        .ok_or_else(|| {
            "this installation has no published peer identity; request its agent card once, then resend"
                .to_string()
        })
}

/// Build the Alpha wire envelope from a persisted peer message.
///
/// Only bounded, already-validated fields are copied. `direction` and `peer_id` stay
/// local: they describe this side's bookkeeping and mean nothing to the receiver.
pub(crate) fn wire_envelope(record: &Value, sender_id: &str) -> Value {
    serde_json::json!({
        "id": record.get("message_id").cloned().unwrap_or(Value::Null),
        "protocol": "alpha-a2a",
        "protocol_version": "1.0",
        "kind": record.get("kind").and_then(Value::as_str).unwrap_or("chat"),
        "sender_id": sender_id,
        "recipients": record.get("recipients").cloned().unwrap_or_else(|| serde_json::json!([])),
        "conversation_id": record.get("conversation_id").cloned().unwrap_or(Value::Null),
        "text": record.get("text").cloned().unwrap_or_else(|| serde_json::json!("")),
        "payload": record.get("payload").cloned().unwrap_or_else(|| serde_json::json!({})),
        "created_at": record.get("created_at").cloned().unwrap_or(Value::Null),
        "reply_to": record.get("reply_to").cloned().unwrap_or(Value::Null),
        "idempotency_key": record.get("idempotency_key").cloned().unwrap_or(Value::Null),
    })
}

/// Deliver a persisted outbound peer message, resolving the wire envelope and identity.
pub(crate) async fn deliver_message(
    repository: Option<&Arc<dyn PeerRepository>>,
    peer_id: &str,
    record: &Value,
) -> DeliveryOutcome {
    let Some(repository) = repository else {
        return DeliveryOutcome::skipped("no peer repository is configured for this installation");
    };
    let scoped = repository.scoped_to(NETWORK_OWNER);
    let sender_id = match local_agent_id(&scoped).await {
        Ok(sender_id) => sender_id,
        Err(detail) => return DeliveryOutcome::skipped(detail),
    };
    let envelope = wire_envelope(record, &sender_id);
    deliver_envelope(Some(repository), peer_id, &envelope).await
}

/// Deliver one envelope to a paired peer over HTTP.
///
/// The envelope must already be the Alpha shape (`id`, `protocol`, `protocol_version`,
/// `kind`, `sender_id`, `recipients`, `conversation_id`, `text`, `payload`,
/// `created_at`). The sender inside it is never trusted for authentication by the
/// receiver; the bearer is.
pub(crate) async fn deliver_envelope(
    repository: Option<&Arc<dyn PeerRepository>>,
    peer_id: &str,
    envelope: &Value,
) -> DeliveryOutcome {
    let Some(repository) = repository else {
        return DeliveryOutcome::skipped("no peer repository is configured for this installation");
    };
    // Peer rows are installation-scoped, not principal-scoped: a pairing belongs to the
    // machine, and `send_message` has already decided which conversation owner may send.
    let repository = repository.scoped_to(NETWORK_OWNER);
    let token = match repository.peer_outbound_token(peer_id).await {
        Ok(Some(token)) if !token.trim().is_empty() => token,
        Ok(_) => {
            return DeliveryOutcome::skipped(
                "no shared peer bearer is bound; re-pair to obtain one before delivering",
            )
        }
        Err(error) => {
            return DeliveryOutcome::skipped(format!(
                "peer credentials are unsupported by this repository: {}",
                error.public_message()
            ))
        }
    };
    let base = match peer_address(&repository, peer_id).await {
        Ok(base) => base,
        Err(detail) => return DeliveryOutcome::skipped(detail),
    };
    let url = match peer_inbound_url(&base) {
        Ok(url) => url,
        Err(detail) => return DeliveryOutcome::failed(0, 0, detail),
    };
    let body = match serde_json::to_vec(envelope) {
        Ok(body) => body,
        Err(error) => return DeliveryOutcome::failed(0, 0, format!("envelope is not JSON: {error}")),
    };
    if body.len() > MAX_ENVELOPE_BYTES {
        return DeliveryOutcome::failed(
            0,
            0,
            format!("envelope is {} bytes; the peer bound is {MAX_ENVELOPE_BYTES}", body.len()),
        );
    }

    let started = Instant::now();
    let mut last_detail = String::from("no attempt was made");
    let mut attempt = 0_u32;
    while attempt < MAX_ATTEMPTS {
        attempt += 1;
        let client = match reqwest::Client::builder().timeout(ATTEMPT_TIMEOUT).build() {
            Ok(client) => client,
            Err(error) => {
                return DeliveryOutcome::failed(
                    attempt,
                    started.elapsed().as_millis(),
                    format!("the HTTP client could not be built: {error}"),
                )
            }
        };
        let result = client
            .post(&url)
            .header(reqwest::header::CONTENT_TYPE, PEER_MEDIA_TYPE)
            .header("X-Alpha-Peer-Token", token.trim())
            .body(body.clone())
            .send()
            .await;
        match result {
            Ok(response) => {
                let status = response.status();
                if status.is_success() {
                    return DeliveryOutcome {
                        state: "delivered",
                        attempts: attempt,
                        latency_ms: started.elapsed().as_millis(),
                        detail: format!("peer accepted the envelope with HTTP {}", status.as_u16()),
                    };
                }
                last_detail = format!("peer answered HTTP {}", status.as_u16());
                let retryable = status.as_u16() == 429 || status.is_server_error();
                if !retryable {
                    return DeliveryOutcome::failed(attempt, started.elapsed().as_millis(), last_detail);
                }
            }
            Err(error) => {
                // Transport failures never include the bearer: it travels in a header, not
                // the URL, so the message is safe to persist.
                let retryable = error.is_timeout() || error.is_connect() || error.is_request();
                last_detail = if error.is_timeout() {
                    format!("peer timed out after {}s", ATTEMPT_TIMEOUT.as_secs())
                } else {
                    format!("peer is unreachable: {error}")
                };
                if !retryable {
                    return DeliveryOutcome::failed(attempt, started.elapsed().as_millis(), last_detail);
                }
            }
        }
        if attempt < MAX_ATTEMPTS {
            let delay = BACKOFF_MS[(attempt as usize - 1).min(BACKOFF_MS.len() - 1)];
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
    }
    DeliveryOutcome::failed(attempt, started.elapsed().as_millis(), last_detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbound_url_keeps_a_path_prefix() {
        assert_eq!(
            peer_inbound_url("https://peer.example/base").unwrap(),
            "https://peer.example/base/api/peer-network/inbound/messages"
        );
        assert_eq!(
            peer_inbound_url("http://127.0.0.1:8181").unwrap(),
            "http://127.0.0.1:8181/api/peer-network/inbound/messages"
        );
        assert_eq!(
            peer_inbound_url("https://peer.example/").unwrap(),
            "https://peer.example/api/peer-network/inbound/messages"
        );
    }

    #[test]
    fn refused_endpoints_never_become_urls() {
        for refused in [
            "file:///etc/passwd",
            "ftp://peer.example",
            "https://user:pass@peer.example",
            "http://169.254.169.254",
            "http://metadata.google.internal/computeMetadata",
            "",
            "not a url",
        ] {
            assert!(peer_inbound_url(refused).is_err(), "{refused} must be refused");
        }
    }

    #[test]
    fn outcomes_only_receipt_real_attempts() {
        assert_eq!(DeliveryOutcome::skipped("x").receipt_state(), None);
        assert_eq!(DeliveryOutcome::failed(1, 1, "x").receipt_state(), Some("failed"));
        let delivered = DeliveryOutcome { state: "delivered", attempts: 1, latency_ms: 1, detail: String::new() };
        assert_eq!(delivered.receipt_state(), Some("delivered"));
    }
}