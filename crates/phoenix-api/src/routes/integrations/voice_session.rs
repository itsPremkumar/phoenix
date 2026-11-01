//! Browser WebSocket sessions: short-lived, one-use, Origin-bound capabilities.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use phoenix_identity::{Action, Principal, Resource};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::AppState;

#[derive(Clone)]
pub(crate) struct VoiceTickets {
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

    fn issue(&self, principal: Principal, origin: String) -> Option<String> {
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

    fn consume(&self, token: &str, origin: &str) -> Option<Principal> {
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
    pub(crate) fn resolve(&self, uri: &Uri, headers: &HeaderMap) -> Result<Option<Principal>, ()> {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionRequest {
    origin: String,
}

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/api/multimodal/voice/session",
        axum::routing::post(create_session),
    )
}

async fn create_session(
    State(state): State<AppState>,
    principal: Principal,
    headers: HeaderMap,
    Json(input): Json<SessionRequest>,
) -> Response {
    if let Err(response) =
        super::browser::require_permission(&state, &principal, Resource::Runs, Action::Create)
    {
        return response;
    }
    if headers.get_all(header::ORIGIN).iter().count() > 1
        || headers
            .get(header::ORIGIN)
            .is_some_and(|header| header.to_str().ok() != Some(input.origin.as_str()))
    {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "browser Origin does not match the session request",
        );
    }
    if input.origin.len() > 512 {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "browser Origin exceeds its length limit",
        );
    }
    let Ok(origin) = url::Url::parse(&input.origin) else {
        return crate::api_error(StatusCode::BAD_REQUEST, "invalid browser Origin");
    };
    if !matches!(origin.scheme(), "http" | "https")
        || origin.origin().ascii_serialization() != input.origin
    {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "browser Origin must contain only scheme, host, and port",
        );
    }
    let request = axum::http::Request::builder()
        .uri("/api/multimodal/voice/session")
        .header(header::ORIGIN, &input.origin)
        .header(
            header::HOST,
            format!("{}:{}", state.config.server.bind, state.config.server.port),
        )
        .body(());
    let Ok(request) = request else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runtime address is invalid",
        );
    };
    if !super::browser::origin_allowed(&state, &request.into_parts().0) {
        return crate::api_error(StatusCode::FORBIDDEN, "WebSocket Origin is not allowed");
    }
    let Ok(mut socket_url) = socket_address(&state.config.server) else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "configure a reachable, credential-free server.public_url for voice WebSockets",
        );
    };
    if origin.scheme() == "https" && socket_url.scheme() != "wss" {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "HTTPS browser voice requires an HTTPS server.public_url",
        );
    }
    let Some(ticket) = state.voice_tickets.issue(principal, input.origin) else {
        return crate::api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "voice session ticket capacity is full",
        );
    };
    socket_url.query_pairs_mut().append_pair("ticket", &ticket);
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"websocket_url":socket_url.as_str(), "expires_in_seconds":30})),
    )
        .into_response()
}

fn socket_address(server: &phoenix_config::ServerConfig) -> Result<url::Url, ()> {
    let base = match server.public_url.as_deref() {
        Some(base) => base.to_owned(),
        None => {
            let host = if server.bind.contains(':') && !server.bind.starts_with('[') {
                format!("[{}]", server.bind)
            } else {
                server.bind.clone()
            };
            format!("http://{host}:{}", server.port)
        }
    };
    let mut address = url::Url::parse(&base).map_err(|_| ())?;
    if !matches!(address.scheme(), "http" | "https")
        || !address.username().is_empty()
        || address.password().is_some()
        || address.host_str().is_none()
        || address
            .host_str()
            .is_some_and(|host| matches!(host, "0.0.0.0" | "[::]" | "::"))
    {
        return Err(());
    }
    let scheme = if address.scheme() == "https" {
        "wss"
    } else {
        "ws"
    };
    address.set_scheme(scheme).map_err(|_| ())?;
    address.set_path("/api/multimodal/voice");
    address.set_query(None);
    address.set_fragment(None);
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use futures_util::{SinkExt, StreamExt};
    use tower::ServiceExt;

    const ORIGIN: &str = "http://127.0.0.1:3001";
    const API_TOKEN: &str = "isolated-voice-session-test-token";

    async fn application(config: phoenix_config::Config) -> Router {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_in_memory("local-user")
                .await
                .unwrap();
        let store = repositories.store_for_owner("local-user");
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        crate::router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            crate::Extras {
                identity_repository: Some(repositories.identity),
                ownership_repository: Some(repositories.ownership),
                health_repository: Some(repositories.health),
                ..Default::default()
            },
        )
    }

    fn config() -> phoenix_config::Config {
        let mut config = phoenix_config::Config::default();
        config.server.api_token = Some(phoenix_security::Secret::new(API_TOKEN));
        config.server.cors_origins = vec![ORIGIN.into()];
        config
    }

    async fn issue(app: &Router, origin: &str, bearer: Option<&str>) -> Response {
        let mut request = axum::http::Request::post("/api/multimodal/voice/session")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(bearer) = bearer {
            request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        }
        app.clone()
            .oneshot(
                request
                    .body(Body::from(json!({"origin":origin}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn session_issuance_is_authenticated_origin_validated_and_never_returns_the_machine_token(
    ) {
        let app = application(config()).await;
        assert_eq!(
            issue(&app, ORIGIN, None).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            issue(&app, ORIGIN, Some("wrong-token")).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            issue(&app, "http://untrusted.invalid", Some(API_TOKEN))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        for invalid in [
            "null",
            "file:///frontend",
            "http://127.0.0.1:3001/",
            "http://user:secret@127.0.0.1:3001",
        ] {
            assert_eq!(
                issue(&app, invalid, Some(API_TOKEN)).await.status(),
                StatusCode::BAD_REQUEST
            );
        }
        let response = issue(&app, ORIGIN, Some(API_TOKEN)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(!String::from_utf8_lossy(&body).contains(API_TOKEN));
        assert_eq!(value["expires_in_seconds"], 30);
        let address = url::Url::parse(value["websocket_url"].as_str().unwrap()).unwrap();
        assert_eq!(address.path(), "/api/multimodal/voice");
        assert_eq!(
            address
                .query_pairs()
                .find(|(key, _)| key == "ticket")
                .unwrap()
                .1
                .len(),
            64
        );
    }

    #[tokio::test]
    async fn session_issuance_refuses_origin_spoofing_and_unreachable_or_insecure_socket_addresses()
    {
        let app = application(config()).await;
        let response = app
            .oneshot(
                axum::http::Request::post("/api/multimodal/voice/session")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {API_TOKEN}"))
                    .header(header::ORIGIN, "http://untrusted.invalid")
                    .body(Body::from(json!({"origin":ORIGIN}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let mut settings = config();
        settings.server.bind = "0.0.0.0".into();
        let app = application(settings).await;
        assert_eq!(
            issue(&app, ORIGIN, Some(API_TOKEN)).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );

        let mut settings = config();
        settings.server.cors_origins = vec!["https://frontend.example".into()];
        let app = application(settings).await;
        assert_eq!(
            issue(&app, "https://frontend.example", Some(API_TOKEN))
                .await
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn authenticated_viewer_cannot_issue_a_voice_execution_ticket() {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_in_memory("local-user")
                .await
                .unwrap();
        let store = repositories.store_for_owner("local-user");
        let mut config = config();
        config.auth.enabled = true;
        config.auth.allow_registration = true;
        let auth =
            crate::auth::AuthService::with_repository(&config, repositories.identity.clone())
                .unwrap();
        auth.register(
            "viewer@example.invalid",
            "correct horse battery staple",
            None,
        )
        .await
        .unwrap();
        let (session, _) = auth
            .login("viewer@example.invalid", "correct horse battery staple")
            .await
            .unwrap();
        let cookie = format!("{}={session}", auth.cookie_name());
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        let app = crate::router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            crate::Extras {
                identity_repository: Some(repositories.identity),
                ownership_repository: Some(repositories.ownership),
                health_repository: Some(repositories.health),
                ..Default::default()
            },
        );
        let response = app
            .oneshot(
                axum::http::Request::post("/api/multimodal/voice/session")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, cookie)
                    .body(Body::from(json!({"origin":ORIGIN}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn real_voice_upgrade_requires_one_use_origin_bound_ticket_and_reports_missing_engines() {
        use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Error as WebSocketError};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut settings = config();
        settings.server.port = listener.local_addr().unwrap().port();
        let app = application(settings).await;
        let response = issue(&app, ORIGIN, Some(API_TOKEN)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16 * 1024).await.unwrap())
                .unwrap();
        let address = body["websocket_url"].as_str().unwrap().to_owned();
        let response = issue(&app, ORIGIN, Some(API_TOKEN)).await;
        let wrong_origin_body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16 * 1024).await.unwrap())
                .unwrap();
        let wrong_origin_address = wrong_origin_body["websocket_url"]
            .as_str()
            .unwrap()
            .to_owned();
        let controller = tokio::spawn(async move {
            crate::server::serve(listener, app, std::future::pending()).await.unwrap();
        });
        let mut request = address.clone().into_client_request().unwrap();
        request
            .headers_mut()
            .insert(header::ORIGIN, ORIGIN.parse().unwrap());
        let (mut socket, response) = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async(request),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);
        let frame = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let capabilities: serde_json::Value =
            serde_json::from_str(frame.to_text().unwrap()).unwrap();
        assert_eq!(capabilities["type"], "capabilities");
        assert!(capabilities["data"]["voice"]["streaming"]["sample_rate"].is_u64());
        let rows = capabilities["data"]["rows"].as_array().unwrap();
        assert!(!rows
            .iter()
            .any(|row| row["capability"] == "stt" && row["status"] == "available"));
        socket
            .send(tokio_tungstenite::tungstenite::Message::Close(None))
            .await
            .unwrap();

        for origin in [ORIGIN, "http://untrusted.invalid"] {
            let mut request = address.clone().into_client_request().unwrap();
            request
                .headers_mut()
                .insert(header::ORIGIN, origin.parse().unwrap());
            match tokio_tungstenite::connect_async(request).await {
                Err(WebSocketError::Http(response)) => {
                    assert_eq!(response.status(), StatusCode::UNAUTHORIZED)
                }
                other => panic!("replayed voice ticket was not refused: {other:?}"),
            }
        }
        for origin in ["http://untrusted.invalid", ORIGIN] {
            let mut request = wrong_origin_address.clone().into_client_request().unwrap();
            request
                .headers_mut()
                .insert(header::ORIGIN, origin.parse().unwrap());
            match tokio_tungstenite::connect_async(request).await {
                Err(WebSocketError::Http(response)) => {
                    assert_eq!(response.status(), StatusCode::UNAUTHORIZED)
                }
                other => panic!("wrong-Origin voice ticket was not refused: {other:?}"),
            }
        }
        let invalid = address.replace("ticket=", "ticket=invalid");
        let mut request = invalid.into_client_request().unwrap();
        request
            .headers_mut()
            .insert(header::ORIGIN, ORIGIN.parse().unwrap());
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {API_TOKEN}").parse().unwrap(),
        );
        match tokio_tungstenite::connect_async(request).await {
            Err(WebSocketError::Http(response)) => {
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED)
            }
            other => panic!("invalid ticket fell back to the bearer credential: {other:?}"),
        }
        controller.abort();
        assert!(controller.await.unwrap_err().is_cancelled());
    }

    #[test]
    fn tickets_are_single_use_origin_bound_and_not_stored_as_plaintext() {
        let tickets = VoiceTickets::default();
        let token = tickets
            .issue(Principal::anonymous(), "http://localhost:3000".into())
            .unwrap();
        assert!(!tickets.entries.lock().unwrap().contains_key(&token));
        assert!(tickets.consume(&token, "http://localhost:3000").is_some());
        assert!(tickets.consume(&token, "http://localhost:3000").is_none());
        let token = tickets
            .issue(Principal::anonymous(), "http://localhost:3000".into())
            .unwrap();
        assert!(tickets.consume(&token, "http://evil.invalid").is_none());
        assert!(tickets.consume(&token, "http://localhost:3000").is_none());
    }

    #[test]
    fn expired_and_duplicate_tickets_fail_closed_and_capacity_is_bounded() {
        let tickets = VoiceTickets {
            lifetime: Duration::ZERO,
            ..Default::default()
        };
        let token = tickets
            .issue(Principal::anonymous(), "http://localhost".into())
            .unwrap();
        assert!(tickets.consume(&token, "http://localhost").is_none());
        let tickets = VoiceTickets {
            capacity: 1,
            ..Default::default()
        };
        let token = tickets
            .issue(Principal::anonymous(), "http://localhost".into())
            .unwrap();
        assert!(tickets
            .issue(Principal::anonymous(), "http://localhost".into())
            .is_none());
        let uri: Uri = format!("/api/multimodal/voice?ticket={token}&ticket={token}")
            .parse()
            .unwrap();
        assert!(tickets.resolve(&uri, &HeaderMap::new()).is_err());
    }

    #[test]
    fn socket_addresses_handle_ipv6_and_refuse_credentials_or_unspecified_binds() {
        let mut config = phoenix_config::ServerConfig::default();
        config.port = 9009;
        assert_eq!(
            socket_address(&config).unwrap().as_str(),
            "ws://127.0.0.1:9009/api/multimodal/voice"
        );
        config.bind = "::1".into();
        assert_eq!(
            socket_address(&config).unwrap().as_str(),
            "ws://[::1]:9009/api/multimodal/voice"
        );
        config.bind = "0.0.0.0".into();
        assert!(socket_address(&config).is_err());
        config.public_url = Some("https://runtime.example".into());
        assert_eq!(
            socket_address(&config).unwrap().as_str(),
            "wss://runtime.example/api/multimodal/voice"
        );
        for invalid in [
            "https://user:secret@runtime.example",
            "file:///runtime",
            "http://0.0.0.0:9009",
        ] {
            config.public_url = Some(invalid.into());
            assert!(socket_address(&config).is_err());
        }
    }

    #[test]
    fn ticket_resolution_requires_one_origin_and_never_accepts_malformed_tickets() {
        let tickets = VoiceTickets::default();
        let token = tickets
            .issue(Principal::service(), "http://localhost".into())
            .unwrap();
        let uri: Uri = format!("/api/multimodal/voice?ticket={token}")
            .parse()
            .unwrap();
        assert!(tickets.resolve(&uri, &HeaderMap::new()).is_err());
        let mut headers = HeaderMap::new();
        headers.append(header::ORIGIN, "http://localhost".parse().unwrap());
        headers.append(header::ORIGIN, "http://evil.invalid".parse().unwrap());
        assert!(tickets.resolve(&uri, &headers).is_err());
        for token in ["short".to_owned(), "z".repeat(64), "".to_owned()] {
            assert!(tickets.consume(&token, "http://localhost").is_none());
        }
    }
}
