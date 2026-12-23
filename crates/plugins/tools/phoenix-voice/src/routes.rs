use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct VoiceTickets {
    entries: Arc<Mutex<HashMap<String, Ticket>>>,
    lifetime: Duration,
    capacity: usize,
}

struct Ticket {
    principal: Principal,
    origin: String,
    expires: Instant,
}

impl Default for VoiceTickets {
    fn default() -> Self {
        Self {
            entries: Arc::default(),
            lifetime: Duration::from_secs(30),
            capacity: 512,
        }
    }
}

impl std::fmt::Debug for VoiceTickets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never lock the ticket table from `Debug`: the contents are runtime
        // state, not configuration.
        f.debug_struct("VoiceTickets")
            .field("lifetime", &self.lifetime)
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

/// A voice session ticket query was rejected: a malformed or ambiguous
/// `ticket` parameter, a missing or repeated `Origin` header, or a ticket that
/// is invalid, expired or bound to a different Origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the voice session ticket is invalid or not bound to this request")]
pub struct TicketRejected;

impl VoiceTickets {
    fn digest(token: &str) -> String {
        hex::encode(Sha256::digest(token.as_bytes()))
    }

    #[must_use]
    pub fn with_lifetime(mut self, lifetime: Duration) -> Self {
        self.lifetime = lifetime;
        self
    }

    #[must_use]
    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity;
        self
    }

    /// Lifetime of an issued ticket; session responses advertise it.
    #[must_use]
    pub fn lifetime(&self) -> Duration {
        self.lifetime
    }

    #[must_use]
    pub fn contains_plaintext(&self, token: &str) -> bool {
        self.entries
            .lock()
            .is_ok_and(|entries| entries.contains_key(token))
    }

    #[must_use]
    pub fn issue(&self, principal: Principal, origin: String) -> Option<String> {
        let now = Instant::now();
        let mut entries = self.entries.lock().ok()?;
        entries.retain(|_, ticket| ticket.expires > now);
        if entries.len() >= self.capacity {
            return None;
        }
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        entries.insert(
            Self::digest(&token),
            Ticket {
                principal,
                origin,
                expires: now + self.lifetime,
            },
        );
        Some(token)
    }

    #[must_use]
    pub fn consume(&self, token: &str, origin: &str) -> Option<Principal> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let ticket = self.entries.lock().ok()?.remove(&Self::digest(token))?;
        if ticket.expires <= Instant::now() || ticket.origin != origin {
            return None;
        }
        Some(ticket.principal)
    }

    /// Resolve the `ticket` query parameter of an upgrade request to its
    /// principal. `Ok(None)` means no ticket was presented at all.
    ///
    /// # Errors
    ///
    /// Returns [`TicketRejected`] when the ticket query is ambiguous or the
    /// ticket is invalid, expired or not bound to the request Origin.
    pub fn resolve(
        &self,
        uri: &axum::http::Uri,
        headers: &HeaderMap,
    ) -> Result<Option<Principal>, TicketRejected> {
        let query = uri.query().unwrap_or_default();
        if query.len() > 4096 {
            return Err(TicketRejected);
        }
        let mut values =
            url::form_urlencoded::parse(query.as_bytes()).filter(|(key, _)| key == "ticket");
        let Some((_, token)) = values.next() else {
            return Ok(None);
        };
        if values.next().is_some() || headers.get_all(header::ORIGIN).iter().count() != 1 {
            return Err(TicketRejected);
        }
        let origin = headers
            .get(header::ORIGIN)
            .and_then(|value| value.to_str().ok())
            .ok_or(TicketRejected)?;
        self.consume(&token, origin)
            .map(Some)
            .ok_or(TicketRejected)
    }
}

#[derive(Clone, Debug, Default)]
pub struct VoiceRouteState {
    pub tickets: VoiceTickets,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRequest {
    pub origin: String,
}

pub fn router(state: VoiceRouteState) -> Router {
    Router::new()
        .route("/api/multimodal/voice/session", post(create_session))
        .with_state(state)
}

pub async fn create_session(
    State(state): State<VoiceRouteState>,
    principal: Option<axum::extract::Extension<Principal>>,
    headers: HeaderMap,
    Json(input): Json<SessionRequest>,
) -> Response {
    let principal = principal.map_or_else(Principal::anonymous, |extension| extension.0);
    if headers.get_all(header::ORIGIN).iter().count() > 1
        || headers
            .get(header::ORIGIN)
            .is_some_and(|header| header.to_str().ok() != Some(input.origin.as_str()))
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "browser Origin does not match the session request"})),
        )
            .into_response();
    }
    if input.origin.len() > 512 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "browser Origin exceeds its length limit"})),
        )
            .into_response();
    }
    let Some(token) = state.tickets.issue(principal, input.origin) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "voice ticketing capacity reached"})),
        )
            .into_response();
    };
    (
        StatusCode::OK,
        Json(json!({
            "token": token,
            "expires_in_secs": state.tickets.lifetime().as_secs()
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    #[tokio::test]
    async fn the_session_response_advertises_the_configured_ticket_lifetime() {
        let state = VoiceRouteState {
            tickets: VoiceTickets::default().with_lifetime(Duration::from_secs(90)),
        };
        let response = create_session(
            State(state),
            None,
            HeaderMap::new(),
            Json(SessionRequest {
                origin: "http://localhost:3000".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 16 * 1024)
            .await
            .expect("read the session body");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("session JSON");
        assert_eq!(value["expires_in_secs"].as_u64(), Some(90));
    }
}
