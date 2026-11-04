//! Runtime HTTP transport, shared by the CLI and wire-level verification.

use std::future::Future;
use std::io;

use axum::serve::ListenerExt;
use axum::Router;
use tokio::net::TcpListener;

/// Serve the prepared API/UI router, including upgrades, until shutdown drains.
///
/// Passing a `Router` directly to `axum::serve` calls `with_state(())` for each
/// accepted connection. With Phoenix's large, layered route table that was
/// expensive enough to serialize page bootstrap requests and exhaust voice's
/// authorization timeout. `into_make_service` resolves that table once; each
/// connection then receives only a cheap clone. Keep Axum's upgrade and graceful
/// shutdown machinery rather than replacing it with an untracked accept loop.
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
        // No connection pooling: exercise the exact path that rebuilt all routes.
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
