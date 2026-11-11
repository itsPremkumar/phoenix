//! Voice HTTP routes and session ticket handlers for Phoenix Voice.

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

impl VoiceTickets {
    fn digest(token: &str) -> String {
        format!("{:x}", Sha256::digest(token.as_bytes()))
    }

    /// Scale the ticket lifetime; a zero lifetime issues immediately expired tickets.
    pub fn with_lifetime(mut self, lifetime: Duration) -> Self {
        self.lifetime = lifetime;
        self
    }

    /// Scale how many live tickets the store accepts before refusing issuance.
    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity;
        self
    }

    /// Whether the raw token string sits in the store. Tickets are kept as digests, so a
    /// `true` means a plaintext token leaked into the store; tests assert this stays false.
    pub fn contains_plaintext(&self, token: &str) -> bool {
        self.entries
            .lock()
            .map(|entries| entries.contains_key(token))
            .unwrap_or(false)
    }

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

    /// A provided ticket is authoritative; invalid/replayed tickets do not fall back to cookies.
    pub fn resolve(
        &self,
        uri: &axum::http::Uri,
        headers: &HeaderMap,
    ) -> Result<Option<Principal>, ()> {
        let query = uri.query().unwrap_or_default();
        if query.len() > 4096 {
            return Err(());
        }
        let mut values =
            url::form_urlencoded::parse(query.as_bytes()).filter(|(key, _)| key == "ticket");
        let Some((_, token)) = values.next() else {
            return Ok(None);
        };
        if values.next().is_some() || headers.get_all(header::ORIGIN).iter().count() != 1 {
            return Err(());
        }
        let origin = headers
            .get(header::ORIGIN)
            .and_then(|value| value.to_str().ok())
            .ok_or(())?;
        self.consume(&token, origin).map(Some).ok_or(())
    }
}

#[derive(Clone, Default)]
pub struct VoiceRouteState {
    pub tickets: VoiceTickets,
}

#[derive(Deserialize)]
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
    let principal = principal.map(|p| p.0).unwrap_or_else(Principal::anonymous);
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
            "expires_in_secs": 30
        })),
    )
        .into_response()
}
