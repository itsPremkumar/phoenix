use std::future::Future;
use std::io;
use std::sync::{Arc, OnceLock};

use axum::body::Body;
use axum::extract::State;
use axum::http::{Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::serve::ListenerExt;
use axum::{Json, Router};
use serde_json::json;
use tokio::net::TcpListener;
use tower::ServiceExt;

/// Router publisher for the interval between binding the API socket and
/// completing server initialization. Liveness is available immediately,
/// readiness stays at 503, and application routes become available together
/// when the fully composed router is published.
#[derive(Clone)]
pub struct StartupRouter {
    inner: Arc<OnceLock<Router>>,
}

impl StartupRouter {
    /// Create the initial 503 router and its one-shot full-router publisher.
    pub fn new() -> (Router, Self) {
        let inner = Arc::new(OnceLock::new());
        let router = Router::new()
            .fallback(any(startup_dispatch))
            .with_state(Arc::clone(&inner));
        (router, Self { inner })
    }

    /// Publish the complete API router. Returns `false` if startup already
    /// published a router, preventing an accidental partial or duplicate swap.
    pub fn publish(&self, router: Router) -> bool {
        self.inner.set(router).is_ok()
    }

    /// Whether the complete API router has been published and is serving.
    pub fn is_ready(&self) -> bool {
        self.inner.get().is_some()
    }
}

async fn startup_dispatch(
    State(inner): State<Arc<OnceLock<Router>>>,
    request: Request<Body>,
) -> Response {
    let Some(router) = inner.get() else {
        return startup_response(&request);
    };

    match router.clone().oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}

fn startup_response(request: &Request<Body>) -> Response {
    if request.uri().path() == "/api/live" {
        if request.method() == Method::GET || request.method() == Method::HEAD {
            return Json(json!({ "status": "ok" })).into_response();
        }
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }

    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "status": "starting", "ready": false })),
    )
        .into_response()
}

pub async fn serve(
    listener: TcpListener,
    router: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    let listener = listener.tap_io(|stream| {
        if let Err(error) = stream.set_nodelay(true) {
            tracing::warn!(%error, "cannot enable TCP_NODELAY on an accepted connection");
        }
    });
    axum::serve(listener, router.into_make_service())
        .with_graceful_shutdown(shutdown)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use axum::extract::{ws, State, WebSocketUpgrade};
    use axum::response::Response;
    use axum::routing::get;
    use futures_util::{SinkExt, StreamExt};
    use tokio::sync::Semaphore;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn startup_router_serves_liveness_but_keeps_readiness_and_api_routes_closed(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (router, publisher) = StartupRouter::new();

        let live_request = Request::builder().uri("/api/live").body(Body::empty())?;
        let live_response = router
            .clone()
            .oneshot(live_request)
            .await
            .map_err(|never| -> Box<dyn std::error::Error> { match never {} })?;
        assert_eq!(live_response.status(), StatusCode::OK);

        for path in [
            "/api/ready",
            "/api/health",
            "/health",
            "/health/ready",
            "/api/threads",
        ] {
            let request = Request::builder().uri(path).body(Body::empty())?;
            let response = router
                .clone()
                .oneshot(request)
                .await
                .map_err(|never| -> Box<dyn std::error::Error> { match never {} })?;
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE, "{path}");
        }

        assert!(!publisher.is_ready());
        Ok(())
    }

    #[tokio::test]
    async fn startup_router_publishes_the_complete_router_once(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (router, publisher) = StartupRouter::new();
        let full_router = Router::new().route(
            "/ready-after-startup",
            axum::routing::get(|| async { "ready" }),
        );

        assert!(publisher.publish(full_router));
        assert!(publisher.is_ready());
        assert!(!publisher.publish(Router::new()));

        let request = Request::builder()
            .uri("/ready-after-startup")
            .body(Body::empty())?;
        let response = router
            .oneshot(request)
            .await
            .map_err(|never| -> Box<dyn std::error::Error> { match never {} })?;
        assert_eq!(response.status(), StatusCode::OK);
        Ok(())
    }

    struct CountedState(Arc<AtomicUsize>);

    impl Clone for CountedState {
        fn clone(&self) -> Self {
            self.0.fetch_add(1, Ordering::Relaxed);
            Self(self.0.clone())
        }
    }

    async fn stateful(State(_state): State<CountedState>) -> &'static str {
        "connected"
    }

    #[tokio::test]
    async fn new_connections_do_not_rebuild_the_large_stateful_route_table() {
        let clones = Arc::new(AtomicUsize::new(0));
        let mut router = Router::new();
        for index in 0..512 {
            router = router.route(&format!("/surface/{index}"), get(stateful));
        }
        let router = router.with_state(CountedState(clones.clone()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(serve(listener, router, shutdown.clone().cancelled_owned()));
        let client = reqwest::Client::builder()
            .no_proxy()
            .pool_max_idle_per_host(0)
            .build()
            .unwrap();
        client
            .get(format!("http://{address}/surface/0"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap();
        let before = clones.load(Ordering::Relaxed);
        let replies = futures_util::future::join_all((0..12).map(|index| {
            let client = &client;
            async move {
                client
                    .get(format!("http://{address}/surface/{index}"))
                    .send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap()
                    .text()
                    .await
                    .unwrap()
            }
        }));
        let replies = tokio::time::timeout(Duration::from_secs(10), replies)
            .await
            .unwrap();
        assert!(replies.iter().all(|body| body == "connected"));
        let per_request_clones = clones.load(Ordering::Relaxed) - before;
        assert!(
            per_request_clones < 12 * 16,
            "all 512 routes must not be cloned on each new connection: {per_request_clones}"
        );
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    async fn upgrade(upgrade: WebSocketUpgrade) -> Response {
        upgrade.on_upgrade(|mut socket| async move {
            socket
                .send(ws::Message::Text("voice-connected".into()))
                .await
                .unwrap();
            while socket
                .recv()
                .await
                .is_some_and(|message| !matches!(message, Ok(ws::Message::Close(_))))
            {}
        })
    }

    #[tokio::test]
    async fn production_transport_retains_real_websocket_upgrades() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(serve(
            listener,
            Router::new().route("/voice", get(upgrade)),
            shutdown.clone().cancelled_owned(),
        ));
        let (mut socket, response) =
            tokio_tungstenite::connect_async(format!("ws://{address}/voice"))
                .await
                .unwrap();
        assert_eq!(response.status(), 101);
        assert_eq!(
            socket.next().await.unwrap().unwrap().into_text().unwrap(),
            "voice-connected"
        );
        socket.close(None).await.unwrap();
        drop(socket);
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    #[derive(Clone)]
    struct DrainState {
        entered: Arc<Semaphore>,
        release: Arc<Semaphore>,
    }

    async fn draining(State(state): State<DrainState>) -> &'static str {
        state.entered.add_permits(1);
        state.release.acquire().await.unwrap().forget();
        "finished before shutdown"
    }

    #[tokio::test]
    async fn shutdown_waits_for_an_in_flight_response_instead_of_dropping_it() {
        let state = DrainState {
            entered: Arc::new(Semaphore::new(0)),
            release: Arc::new(Semaphore::new(0)),
        };
        let router = Router::new()
            .route("/work", get(draining))
            .with_state(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let mut server = tokio::spawn(serve(listener, router, shutdown.clone().cancelled_owned()));
        let client = tokio::spawn(async move {
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .get(format!("http://{address}/work"))
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap()
        });
        tokio::time::timeout(Duration::from_secs(5), state.entered.acquire())
            .await
            .unwrap()
            .unwrap()
            .forget();
        shutdown.cancel();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut server)
                .await
                .is_err(),
            "shutdown must wait for the active handler"
        );
        state.release.add_permits(1);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), client)
                .await
                .unwrap()
                .unwrap(),
            "finished before shutdown"
        );
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}
