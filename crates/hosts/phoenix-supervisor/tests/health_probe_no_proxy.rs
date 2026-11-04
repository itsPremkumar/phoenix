//! The readiness probe must never be sent through an environment proxy.
//!
//! Phoenix binds only to loopback. A default `reqwest` client reads `HTTP_PROXY`
//! and `ALL_PROXY` from the machine and would hand `GET /api/ready` for
//! `127.0.0.1:<port>` to that proxy. The proxy cannot reach this host's private
//! listener, so the probe reports `Unreachable` and the supervisor restarts a
//! perfectly healthy server. That restart loop was observed in the field on a
//! machine with a short-lived session proxy configured.
//!
//! This lives in its own integration-test binary because proxy settings are
//! process-wide environment state; it must not race other tests in the crate.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use phoenix_supervisor::{HealthProbe, HealthState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const READY_BODY: &str = "{\"status\":\"ready\",\"version\":\"0.1.0\"}";

#[tokio::test]
async fn the_loopback_probe_bypasses_an_environment_proxy() {
    // The real Phoenix server, reduced to one HTTP response. The probe may try
    // /api/ready first and /api/live or /api/health when a route looks wrong,
    // so this listener answers every request it receives.
    let server_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind the loopback stand-in server");
    let server_addr = server_listener
        .local_addr()
        .expect("read the stand-in server address");
    let server_task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = server_listener.accept().await else {
                break;
            };
            let mut request = [0u8; 2048];
            let _ = socket.read(&mut request).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                READY_BODY.len(),
                READY_BODY
            );
            if socket.write_all(response.as_bytes()).await.is_err() {
                break;
            }
            let _ = socket.flush().await;
        }
    });

    // A working proxy that answers 502. If the probe honours the environment we
    // see both a non-healthy report and a connection recorded here.
    let proxy_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind the environment-proxy stand-in");
    let proxy_addr = proxy_listener.local_addr().expect("read the proxy address");
    let proxy_contacted = Arc::new(AtomicBool::new(false));
    let contacted = Arc::clone(&proxy_contacted);
    let proxy_task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = proxy_listener.accept().await else {
                break;
            };
            contacted.store(true, Ordering::SeqCst);
            let mut request = [0u8; 2048];
            let _ = socket.read(&mut request).await;
            let response =
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            if socket.write_all(response.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    // Both spellings are read on different platforms and by different reqwest
    // versions. NO_PROXY is cleared so a bypass in the environment cannot make
    // this test pass for the wrong reason.
    for key in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::set_var(key, format!("http://{proxy_addr}"));
    }
    for key in ["NO_PROXY", "no_proxy"] {
        std::env::remove_var(key);
    }

    let probe = HealthProbe::new(
        &format!("http://{server_addr}"),
        Duration::from_secs(5),
        None,
    )
    .expect("build the health probe");

    let report = probe.probe().await;

    assert_eq!(
        report.state,
        HealthState::Healthy,
        "a loopback readiness check must succeed with a proxy configured; route={} detail={}",
        report.route,
        report.detail
    );
    assert_eq!(
        report.status_code,
        Some(200),
        "the probe should have reached the local server directly"
    );
    assert!(
        !proxy_contacted.load(Ordering::SeqCst),
        "the loopback probe contacted the environment proxy"
    );

    server_task.abort();
    proxy_task.abort();
}
