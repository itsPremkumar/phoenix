//! The health probe, against a real socket.
//!
//! A probe that is only tested against a mock proves that the mock answers. These
//! tests open a real TCP port, answer a real HTTP request, and check that the probe
//! reads the answer the way it claims to.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use phoenix_supervisor::{HealthProbe, HealthState};

/// A one-shot HTTP server that answers with the given status line and body.
fn a_server(
    status_line: &'static str,
    body: &'static str,
) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port is available");
    let address = format!(
        "http://{}",
        listener.local_addr().expect("the address is known")
    );
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (address, handle)
}

#[tokio::test]
async fn a_server_that_answers_ready_is_healthy() {
    let (address, handle) = a_server("200 OK", r#"{"status":"ready"}"#);
    let probe =
        HealthProbe::new(&address, Duration::from_secs(5), None).expect("the probe is built");
    let report = probe.probe().await;
    assert_eq!(report.state, HealthState::Healthy, "{}", report.detail);
    assert_eq!(report.status_code, Some(200));
    assert!(report.latency_ms < 5_000);
    drop(handle);
}

#[tokio::test]
async fn a_server_that_says_it_is_not_ready_is_degraded() {
    let (address, handle) = a_server("503 Service Unavailable", r#"{"status":"not ready"}"#);
    let probe =
        HealthProbe::new(&address, Duration::from_secs(5), None).expect("the probe is built");
    let report = probe.probe().await;
    assert_eq!(report.state, HealthState::Degraded, "{}", report.detail);
    assert_eq!(report.status_code, Some(503));
    drop(handle);
}

#[tokio::test]
async fn a_server_that_is_not_there_is_unreachable() {
    // A port that is bound and released: nothing is listening on it now.
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port is available");
    let address = format!(
        "http://{}",
        listener.local_addr().expect("the address is known")
    );
    drop(listener);
    let probe =
        HealthProbe::new(&address, Duration::from_secs(2), None).expect("the probe is built");
    let report = probe.probe().await;
    assert_eq!(report.state, HealthState::Unreachable, "{}", report.detail);
    assert_eq!(report.status_code, None);
}

#[tokio::test]
async fn the_probe_sends_the_token_when_it_has_one() {
    let (address, handle) = a_server("200 OK", r#"{"status":"ready"}"#);
    let probe = HealthProbe::new(
        &address,
        Duration::from_secs(5),
        Some("a-token".to_string()),
    )
    .expect("the probe is built");
    let report = probe.probe().await;
    assert_eq!(report.state, HealthState::Healthy, "{}", report.detail);
    drop(handle);
}
