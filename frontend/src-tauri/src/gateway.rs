//! Gateway identity, ownership, and readiness policy for the desktop shell.
//!
//! The shell talks to a Phoenix gateway on one configured endpoint. That
//! gateway may already be running (started independently, for example by the
//! operator's supervised service) or may be spawned by this app. The rules in
//! this module decide which of those is true before the shell adopts a
//! listener, and what app exit does with the process afterwards.
//!
//! Identity today is the gateway version reported by `/api/ready` plus the
//! endpoint that answered. The gateway does not report an instance id, so two
//! gateways of the same version cannot be told apart; adding one to the health
//! payload is a recorded follow-up rather than something invented here.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// Socket timeout for a connection attempt and the complete request exchange.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(500);

/// Maximum response size accepted from the local gateway readiness route.
const MAX_PROBE_RESPONSE_BYTES: usize = 16 * 1024;

/// The readiness route the gateway already serves. It shares its payload with
/// `/api/health`: a JSON object with `status` and `version`.
const READY_PATH: &str = "/api/ready";

/// The identity a gateway reports about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayIdentity {
    /// Gateway version reported by the readiness payload.
    pub version: String,
    /// Endpoint that answered, as `host:port`.
    pub endpoint: String,
}

/// The identity the desktop shell expects on its endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedIdentity {
    /// Version of the gateway shipped with this desktop app.
    pub version: String,
    /// Configured endpoint, as `host:port`.
    pub endpoint: String,
}

/// What the readiness probe found on the configured endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// Nothing accepted a connection on the endpoint.
    NoListener,
    /// Phoenix is listening but its application router is still starting.
    Starting { detail: String },
    /// A listener answered, but not with a Phoenix identity.
    Unidentified { detail: String },
    /// A listener answered with a Phoenix identity.
    Identified(GatewayIdentity),
}

impl ProbeOutcome {
    /// A redacted one-line description for diagnostics.
    pub fn describe(&self) -> String {
        match self {
            Self::NoListener => "nothing is listening".to_string(),
            Self::Starting { detail } => detail.clone(),
            Self::Unidentified { detail } => detail.clone(),
            Self::Identified(identity) => format!(
                "a Phoenix gateway reporting version {} answered at {}",
                identity.version, identity.endpoint
            ),
        }
    }
}

/// Why a listener was not adopted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityMismatch {
    /// The listener reports a different gateway version.
    Version { expected: String, found: String },
    /// The identity answered for a different endpoint than the configured one.
    Endpoint { expected: String, found: String },
    /// The listener did not identify as Phoenix at all.
    Unidentified { detail: String },
}

impl IdentityMismatch {
    /// A redacted, actionable explanation for the log and the operator.
    pub fn describe(&self, endpoint: &str) -> String {
        match self {
            Self::Version { expected, found } => format!(
                "a Phoenix gateway is already running at {endpoint} but reports version {found}; this app expects {expected}. Stop that gateway or install the matching version."
            ),
            Self::Endpoint { expected, found } => format!(
                "a Phoenix gateway answered for {found}, but this app is configured for {expected}; check the host/port configuration."
            ),
            Self::Unidentified { detail } => format!(
                "{detail}. The listener was left untouched; this app did not adopt it."
            ),
        }
    }
}

/// What to do about the endpoint after the identity probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adoption {
    /// A matching gateway already runs; reuse it and never own it.
    Adopt(GatewayIdentity),
    /// A Phoenix gateway is still starting; probe again before deciding.
    WaitForReady,
    /// Nothing is listening; start the bundled gateway.
    Spawn,
    /// Something else is listening; report it and never adopt it.
    Reject(IdentityMismatch),
}

/// Decide whether a probed listener may be adopted.
pub fn decide_adoption(probe: ProbeOutcome, expected: &ExpectedIdentity) -> Adoption {
    match probe {
        ProbeOutcome::NoListener => Adoption::Spawn,
        ProbeOutcome::Starting { .. } => Adoption::WaitForReady,
        ProbeOutcome::Unidentified { detail } => {
            Adoption::Reject(IdentityMismatch::Unidentified { detail })
        }
        ProbeOutcome::Identified(identity) => {
            if identity.endpoint != expected.endpoint {
                Adoption::Reject(IdentityMismatch::Endpoint {
                    expected: expected.endpoint.clone(),
                    found: identity.endpoint,
                })
            } else if identity.version != expected.version {
                Adoption::Reject(IdentityMismatch::Version {
                    expected: expected.version.clone(),
                    found: identity.version,
                })
            } else {
                Adoption::Adopt(identity)
            }
        }
    }
}

/// Probe the gateway identity on `endpoint` (`host:port`) through the existing
/// readiness route.
pub fn probe_gateway(endpoint: &str) -> ProbeOutcome {
    let addresses = match endpoint.to_socket_addrs() {
        Ok(addresses) => addresses.collect::<Vec<_>>(),
        Err(error) => {
            return ProbeOutcome::Unidentified {
                detail: format!("the endpoint {endpoint} could not be resolved: {error}"),
            };
        }
    };
    let stream = match connect(addresses) {
        Ok(stream) => stream,
        Err(error) => return classify_connection_error(error, endpoint),
    };
    match exchange(stream, endpoint) {
        Ok(raw) => classify_response(&raw, endpoint),
        Err(error) => ProbeOutcome::Unidentified {
            detail: format!(
                "the listener at {endpoint} accepted a connection but did not answer: {error}"
            ),
        },
    }
}

fn connect(addresses: Vec<SocketAddr>) -> std::io::Result<TcpStream> {
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let mut last_refusal = None;
    let mut last_other = None;
    for address in addresses {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "gateway connection attempts exceeded their deadline",
            ));
        }
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => return Ok(stream),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                last_refusal = Some(error);
            }
            Err(error) => last_other = Some(error),
        }
    }
    Err(last_other.or(last_refusal).unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "the endpoint resolved to no addresses",
        )
    }))
}

fn classify_connection_error(error: std::io::Error, endpoint: &str) -> ProbeOutcome {
    if error.kind() == std::io::ErrorKind::ConnectionRefused {
        ProbeOutcome::NoListener
    } else {
        ProbeOutcome::Unidentified {
            detail: format!("the endpoint {endpoint} could not be reached: {error}"),
        }
    }
}

fn exchange(mut stream: TcpStream, endpoint: &str) -> std::io::Result<Vec<u8>> {
    exchange_with_timeout(&mut stream, endpoint, PROBE_TIMEOUT)
}

fn exchange_with_timeout(
    stream: &mut TcpStream,
    endpoint: &str,
    timeout: Duration,
) -> std::io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let request =
        format!("GET {READY_PATH} HTTP/1.1\r\nHost: {endpoint}\r\nConnection: close\r\n\r\n");
    stream.set_write_timeout(Some(remaining_time(deadline)?))?;
    stream.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        stream.set_read_timeout(Some(remaining_time(deadline)?))?;
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                let bytes = buffer.get(..read).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "gateway identity response exceeded the read buffer",
                    )
                })?;
                append_response_bytes(&mut raw, bytes)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(raw)
}

fn remaining_time(deadline: Instant) -> std::io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "gateway identity exchange exceeded its deadline",
        ));
    }
    Ok(remaining)
}

fn append_response_bytes(raw: &mut Vec<u8>, bytes: &[u8]) -> std::io::Result<()> {
    if raw.len().saturating_add(bytes.len()) > MAX_PROBE_RESPONSE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("gateway identity response exceeded the {MAX_PROBE_RESPONSE_BYTES}-byte limit"),
        ));
    }
    raw.try_reserve(bytes.len())
        .map_err(std::io::Error::other)?;
    raw.extend_from_slice(bytes);
    Ok(())
}

/// The parts of an HTTP response the identity probe needs.
struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

fn parse_response(raw: &[u8]) -> Result<HttpResponse, String> {
    let header_end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "the response had no complete HTTP header".to_string())?;
    let header = raw
        .get(..header_end)
        .ok_or_else(|| "the response header range was invalid".to_string())?;
    let head = std::str::from_utf8(header)
        .map_err(|_| "the HTTP header was not valid UTF-8".to_string())?;
    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "the response had no status line".to_string())?;
    let mut status_parts = status_line.split_ascii_whitespace();
    if !matches!(status_parts.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
        return Err("the response status line did not use HTTP/1.0 or HTTP/1.1".to_string());
    }
    let status_code = status_parts
        .next()
        .ok_or_else(|| format!("the status line `{status_line}` has no status code"))?;
    let status = status_code
        .parse::<u16>()
        .map_err(|_| format!("the status code `{status_code}` is not a number"))?;
    let mut content_length = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| "the content-length header was not a valid byte count".to_string())?;
            if content_length.is_some_and(|previous| previous != parsed) {
                return Err("the response contained conflicting content-length headers".to_string());
            }
            content_length = Some(parsed);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if !value.eq_ignore_ascii_case("chunked") {
                return Err("the response used an unsupported transfer encoding".to_string());
            }
            chunked = true;
        }
    }
    if chunked && content_length.is_some() {
        return Err(
            "the response contained both chunked transfer encoding and content-length".to_string(),
        );
    }
    let body_start = header_end
        .checked_add(4)
        .ok_or_else(|| "the HTTP header length overflowed".to_string())?;
    let remainder = raw
        .get(body_start..)
        .ok_or_else(|| "the HTTP body range was invalid".to_string())?;
    let body = if chunked {
        decode_chunked(remainder)?
    } else if let Some(length) = content_length {
        if remainder.len() != length {
            return Err(format!(
                "the response body had {} bytes but declared {length}",
                remainder.len()
            ));
        }
        remainder.to_vec()
    } else {
        remainder.to_vec()
    };
    Ok(HttpResponse { status, body })
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoded = Vec::new();
    loop {
        let line_end = data
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| "the chunked body ended inside a chunk size".to_string())?;
        let size_bytes = data
            .get(..line_end)
            .ok_or_else(|| "the chunk size range was invalid".to_string())?;
        let size_line = std::str::from_utf8(size_bytes)
            .map_err(|_| "the chunk size was not valid UTF-8".to_string())?;
        let size_text = size_line.split(';').next().map_or("", str::trim);
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| format!("the chunk size `{size_text}` is not hexadecimal"))?;
        let chunk_start = line_end
            .checked_add(2)
            .ok_or_else(|| "the chunk size boundary overflowed".to_string())?;
        data = data
            .get(chunk_start..)
            .ok_or_else(|| "the chunk body range was invalid".to_string())?;
        if size == 0 {
            let trailer_bytes = if data.starts_with(b"\r\n") {
                2
            } else {
                data.windows(4)
                    .position(|window| window == b"\r\n\r\n")
                    .map(|position| position + 4)
                    .ok_or_else(|| {
                        "the chunked body ended inside its trailer section".to_string()
                    })?
            };
            if trailer_bytes != data.len() {
                return Err("the chunked body contained data after its trailers".to_string());
            }
            return Ok(decoded);
        }
        let chunk = data
            .get(..size)
            .ok_or_else(|| "the chunked body ended inside a chunk".to_string())?;
        decoded.extend_from_slice(chunk);
        data = data
            .get(size..)
            .and_then(|rest| rest.strip_prefix(b"\r\n".as_slice()))
            .ok_or_else(|| "a chunk was not terminated by CRLF".to_string())?;
    }
}

fn classify_response(raw: &[u8], endpoint: &str) -> ProbeOutcome {
    let response = match parse_response(raw) {
        Ok(response) => response,
        Err(detail) => {
            return ProbeOutcome::Unidentified {
                detail: format!(
                    "the listener at {endpoint} did not answer like an HTTP server: {detail}"
                ),
            };
        }
    };
    if response.status != 200 && response.status != 503 {
        return ProbeOutcome::Unidentified {
            detail: format!(
                "the listener at {endpoint} answered HTTP {} without a Phoenix identity",
                response.status
            ),
        };
    }
    let payload: serde_json::Value = match serde_json::from_slice(&response.body) {
        Ok(payload) => payload,
        Err(_) => {
            return ProbeOutcome::Unidentified {
                detail: format!(
                    "the listener at {endpoint} answered HTTP {} without a JSON body",
                    response.status
                ),
            };
        }
    };
    let starting = payload.get("status").and_then(serde_json::Value::as_str) == Some("starting")
        && payload.get("ready").and_then(serde_json::Value::as_bool) == Some(false);
    if response.status == 503 && starting {
        return ProbeOutcome::Starting {
            detail: format!("the Phoenix gateway at {endpoint} is still starting"),
        };
    }
    if response.status != 200 {
        return ProbeOutcome::Unidentified {
            detail: format!(
                "the listener at {endpoint} answered HTTP {} without a Phoenix identity",
                response.status
            ),
        };
    }
    if starting {
        return ProbeOutcome::Starting {
            detail: format!("the Phoenix gateway at {endpoint} is still starting"),
        };
    }
    if payload.get("status").and_then(serde_json::Value::as_str) != Some("ready") {
        return ProbeOutcome::Unidentified {
            detail: format!("the listener at {endpoint} answered HTTP 200 without a ready status"),
        };
    }
    match payload.get("version").and_then(serde_json::Value::as_str) {
        Some(version) if !version.trim().is_empty() => ProbeOutcome::Identified(GatewayIdentity {
            version: sanitize(version, 64),
            endpoint: endpoint.to_string(),
        }),
        _ => ProbeOutcome::Unidentified {
            detail: format!(
                "the listener at {endpoint} answered HTTP 200 without a Phoenix version field"
            ),
        },
    }
}

/// Keep a bounded, single-line excerpt that is safe to log.
fn sanitize(text: &str, limit: usize) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Who owns the running gateway process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayOwnership {
    /// This app started the gateway.
    Spawned,
    /// The gateway was already running when this app found it.
    Adopted,
}

/// What app exit does with the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitAction {
    /// Ask the gateway to drain, wait, then terminate its process tree.
    Terminate,
    /// Leave the process running.
    Preserve,
}

/// The exit policy: only a gateway this app spawned may be terminated.
pub fn exit_action(ownership: GatewayOwnership) -> ExitAction {
    match ownership {
        GatewayOwnership::Spawned => ExitAction::Terminate,
        GatewayOwnership::Adopted => ExitAction::Preserve,
    }
}

/// What the spawned gateway process is doing during the readiness wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildObservation {
    /// The process is still running.
    Running,
    /// The process exited on its own.
    Exited(String),
    /// The process state could not be read.
    Uninspectable(String),
}

/// Why the bounded readiness wait ended without a ready gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadinessFailure {
    /// The bounded wait elapsed.
    TimedOut { waited: Duration },
    /// The spawned process exited first.
    ChildExited { status: String },
    /// The spawned process could not be inspected.
    ChildUninspectable { detail: String },
}

impl ReadinessFailure {
    /// A redacted, actionable explanation: which binary, which endpoint, why.
    pub fn describe(&self, binary: &str, endpoint: &str) -> String {
        match self {
            Self::TimedOut { waited } => format!(
                "the Phoenix gateway {binary} did not become ready at {endpoint} within {}ms",
                waited.as_millis()
            ),
            Self::ChildExited { status } => format!(
                "the Phoenix gateway {binary} exited before becoming ready at {endpoint} ({})",
                sanitize(status, 160)
            ),
            Self::ChildUninspectable { detail } => format!(
                "the Phoenix gateway {binary} could not be inspected at {endpoint}: {}",
                sanitize(detail, 160)
            ),
        }
    }
}

/// One step of the bounded readiness wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitDecision {
    /// The gateway answered with a matching identity.
    Ready,
    /// Keep polling until the deadline.
    KeepWaiting,
    /// Stop waiting.
    Failed(ReadinessFailure),
}

/// Classify one poll of a spawned gateway.
///
/// A ready response is accepted only while the launched child is still
/// inspectable and running. Otherwise an exited or uninspectable child fails
/// fast, and a running child keeps the wait bounded by `timeout`.
pub fn classify_wait(
    ready: bool,
    child: ChildObservation,
    waited: Duration,
    timeout: Duration,
) -> WaitDecision {
    match child {
        ChildObservation::Exited(status) => {
            WaitDecision::Failed(ReadinessFailure::ChildExited { status })
        }
        ChildObservation::Uninspectable(detail) => {
            WaitDecision::Failed(ReadinessFailure::ChildUninspectable { detail })
        }
        ChildObservation::Running if ready => WaitDecision::Ready,
        ChildObservation::Running if waited >= timeout => {
            WaitDecision::Failed(ReadinessFailure::TimedOut { waited })
        }
        ChildObservation::Running => WaitDecision::KeepWaiting,
    }
}

/// Why the gateway could not be brought up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupFailure {
    /// A listener exists but is not the expected Phoenix gateway.
    Identity(IdentityMismatch),
    /// A compatible Phoenix gateway did not finish starting in time.
    ExistingGatewayNotReady { waited: Duration },
    /// A concurrent desktop startup did not finish in time.
    StartupInProgress { waited: Duration },
    /// The gateway configuration could not be prepared.
    Configuration { detail: String },
    /// The gateway lifecycle state could not be read or updated safely.
    Lifecycle { detail: String },
    /// A restart or app shutdown cancelled startup before the gateway was ready.
    Cancelled,
    /// No candidate binary could be launched.
    NoBinary { tried: Vec<String> },
    /// A spawned gateway never became ready.
    NotReady {
        binary: String,
        failure: ReadinessFailure,
    },
}

impl StartupFailure {
    /// A redacted, actionable explanation for the log and the operator.
    pub fn describe(&self, endpoint: &str) -> String {
        match self {
            Self::Identity(mismatch) => mismatch.describe(endpoint),
            Self::ExistingGatewayNotReady { waited } => format!(
                "the Phoenix gateway already listening at {endpoint} did not become ready within {}ms; it was left running",
                waited.as_millis()
            ),
            Self::StartupInProgress { waited } => format!(
                "a concurrent Phoenix gateway startup did not finish at {endpoint} within {}ms",
                waited.as_millis()
            ),
            Self::Configuration { detail } => format!(
                "the Phoenix gateway configuration could not be prepared: {}",
                sanitize(detail, 160)
            ),
            Self::Lifecycle { detail } => format!(
                "the Phoenix gateway lifecycle could not be coordinated: {}",
                sanitize(detail, 160)
            ),
            Self::Cancelled => "Phoenix gateway startup was cancelled by a restart or app shutdown".to_string(),
            Self::NoBinary { tried } => format!(
                "no Phoenix gateway binary could be launched for {endpoint}; tried: {}",
                if tried.is_empty() {
                    "none found".to_string()
                } else {
                    tried.join(", ")
                }
            ),
            Self::NotReady { binary, failure } => failure.describe(binary, endpoint),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        append_response_bytes, classify_connection_error, classify_wait, decide_adoption,
        exchange_with_timeout, exit_action, parse_response, ChildObservation, ExitAction,
        ExpectedIdentity, GatewayIdentity, GatewayOwnership, IdentityMismatch, ProbeOutcome,
        ReadinessFailure, WaitDecision, MAX_PROBE_RESPONSE_BYTES,
    };
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    const TEST_ENDPOINT: &str = "127.0.0.1:8181";

    fn expected() -> ExpectedIdentity {
        ExpectedIdentity {
            version: env!("CARGO_PKG_VERSION").to_string(),
            endpoint: TEST_ENDPOINT.to_string(),
        }
    }

    fn identified(version: &str) -> ProbeOutcome {
        ProbeOutcome::Identified(GatewayIdentity {
            version: version.to_string(),
            endpoint: TEST_ENDPOINT.to_string(),
        })
    }

    #[test]
    fn a_matching_version_and_endpoint_are_adopted() {
        assert_eq!(
            decide_adoption(identified(env!("CARGO_PKG_VERSION")), &expected()),
            super::Adoption::Adopt(GatewayIdentity {
                version: env!("CARGO_PKG_VERSION").to_string(),
                endpoint: TEST_ENDPOINT.to_string(),
            })
        );
    }

    #[test]
    fn a_mismatched_version_is_rejected() {
        assert_eq!(
            decide_adoption(identified("0.0.9"), &expected()),
            super::Adoption::Reject(IdentityMismatch::Version {
                expected: env!("CARGO_PKG_VERSION").to_string(),
                found: "0.0.9".to_string(),
            })
        );
    }

    #[test]
    fn a_mismatched_endpoint_is_rejected() {
        let probe = ProbeOutcome::Identified(GatewayIdentity {
            version: env!("CARGO_PKG_VERSION").to_string(),
            endpoint: "127.0.0.1:9999".to_string(),
        });
        assert_eq!(
            decide_adoption(probe, &expected()),
            super::Adoption::Reject(IdentityMismatch::Endpoint {
                expected: TEST_ENDPOINT.to_string(),
                found: "127.0.0.1:9999".to_string(),
            })
        );
    }

    #[test]
    fn a_listener_without_a_phoenix_identity_is_rejected() {
        let probe = ProbeOutcome::Unidentified {
            detail: format!("the listener at {TEST_ENDPOINT} answered HTTP 404"),
        };
        assert!(matches!(
            decide_adoption(probe, &expected()),
            super::Adoption::Reject(IdentityMismatch::Unidentified { .. })
        ));
    }

    #[test]
    fn no_listener_takes_the_spawn_path() {
        assert_eq!(
            decide_adoption(ProbeOutcome::NoListener, &expected()),
            super::Adoption::Spawn
        );
    }

    #[test]
    fn a_starting_gateway_is_probed_again_before_adoption() {
        assert_eq!(
            decide_adoption(
                ProbeOutcome::Starting {
                    detail: "gateway is starting".to_string(),
                },
                &expected()
            ),
            super::Adoption::WaitForReady
        );
    }

    #[test]
    fn only_a_spawned_gateway_is_terminated() {
        assert_eq!(
            exit_action(GatewayOwnership::Spawned),
            ExitAction::Terminate
        );
        assert_eq!(exit_action(GatewayOwnership::Adopted), ExitAction::Preserve);
    }

    #[test]
    fn readiness_before_the_deadline_keeps_waiting() {
        assert_eq!(
            classify_wait(
                false,
                ChildObservation::Running,
                Duration::from_secs(1),
                Duration::from_secs(10)
            ),
            WaitDecision::KeepWaiting
        );
    }

    #[test]
    fn the_readiness_timeout_is_classified() {
        assert_eq!(
            classify_wait(
                false,
                ChildObservation::Running,
                Duration::from_secs(10),
                Duration::from_secs(10)
            ),
            WaitDecision::Failed(ReadinessFailure::TimedOut {
                waited: Duration::from_secs(10)
            })
        );
    }

    #[test]
    fn an_exited_child_is_classified_before_the_timeout() {
        assert_eq!(
            classify_wait(
                false,
                ChildObservation::Exited("exit status: 1".to_string()),
                Duration::from_secs(1),
                Duration::from_secs(10)
            ),
            WaitDecision::Failed(ReadinessFailure::ChildExited {
                status: "exit status: 1".to_string()
            })
        );
    }

    #[test]
    fn an_uninspectable_child_is_classified() {
        assert_eq!(
            classify_wait(
                false,
                ChildObservation::Uninspectable("access denied".to_string()),
                Duration::from_secs(1),
                Duration::from_secs(10)
            ),
            WaitDecision::Failed(ReadinessFailure::ChildUninspectable {
                detail: "access denied".to_string()
            })
        );
    }

    #[test]
    fn a_ready_listener_does_not_hide_an_exited_child() {
        assert_eq!(
            classify_wait(
                true,
                ChildObservation::Exited("exit status: 1".to_string()),
                Duration::from_secs(10),
                Duration::from_secs(10)
            ),
            WaitDecision::Failed(ReadinessFailure::ChildExited {
                status: "exit status: 1".to_string()
            })
        );
    }

    #[test]
    fn a_ready_listener_is_not_accepted_when_the_child_cannot_be_inspected() {
        assert_eq!(
            classify_wait(
                true,
                ChildObservation::Uninspectable("access denied".to_string()),
                Duration::from_secs(1),
                Duration::from_secs(10)
            ),
            WaitDecision::Failed(ReadinessFailure::ChildUninspectable {
                detail: "access denied".to_string()
            })
        );
    }

    #[test]
    fn a_ready_payload_with_content_length_is_parsed() -> Result<(), String> {
        let raw = concat!(
            "HTTP/1.1 200 OK\r\n",
            "content-type: application/json\r\n",
            "content-length: 36\r\n",
            "connection: close\r\n",
            "\r\n",
            "{\"status\":\"ready\",\"version\":\"0.1.0\"}"
        );
        let response = parse_response(raw.as_bytes())?;
        assert_eq!(response.status, 200);
        assert_eq!(
            response.body,
            b"{\"status\":\"ready\",\"version\":\"0.1.0\"}"
        );
        Ok(())
    }

    #[test]
    fn a_chunked_payload_is_decoded() -> Result<(), String> {
        let raw = concat!(
            "HTTP/1.1 200 OK\r\n",
            "transfer-encoding: chunked\r\n",
            "\r\n",
            "13\r\n{\"version\":\"0.1.0\"}\r\n",
            "0\r\n\r\n"
        );
        let response = parse_response(raw.as_bytes())?;
        assert_eq!(response.body, b"{\"version\":\"0.1.0\"}");
        Ok(())
    }

    #[test]
    fn a_chunked_payload_requires_complete_terminated_trailers() -> Result<(), String> {
        let malformed = [
            b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n0\r\n".as_slice(),
            b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\nx".as_slice(),
        ];
        for response in malformed {
            if parse_response(response).is_ok() {
                return Err("a truncated or trailing chunked response was accepted".to_string());
            }
        }

        let response = parse_response(
            b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n1\r\nx\r\n0\r\nchecksum: ok\r\n\r\n",
        )?;
        assert_eq!(response.body, b"x");
        Ok(())
    }

    #[test]
    fn a_response_without_headers_is_an_error() {
        assert!(parse_response(b"garbage").is_err());
        assert!(parse_response(b"NOTHTTP 200 OK\r\ncontent-length: 2\r\n\r\n{}").is_err());
    }

    #[test]
    fn a_foreign_200_response_is_not_identified() {
        let raw = concat!(
            "HTTP/1.1 200 OK\r\n",
            "content-type: application/json\r\n",
            "content-length: 17\r\n",
            "\r\n",
            "{\"hello\":\"world\"}"
        );
        assert!(matches!(
            super::classify_response(raw.as_bytes(), TEST_ENDPOINT),
            ProbeOutcome::Unidentified { .. }
        ));
    }

    #[test]
    fn a_non_200_response_is_not_identified() {
        let raw = "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\n\r\n";
        assert!(matches!(
            super::classify_response(raw.as_bytes(), TEST_ENDPOINT),
            ProbeOutcome::Unidentified { .. }
        ));
    }

    #[test]
    fn a_starting_payload_is_reported_as_in_progress() {
        let body = "{\"status\":\"starting\",\"ready\":false}";
        let raw = format!(
            "HTTP/1.1 503 Service Unavailable\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(
            super::classify_response(raw.as_bytes(), TEST_ENDPOINT),
            ProbeOutcome::Starting {
                detail: format!("the Phoenix gateway at {TEST_ENDPOINT} is still starting")
            }
        );
    }

    #[test]
    fn a_live_listener_with_a_ready_payload_is_identified() -> std::io::Result<()> {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let endpoint = listener.local_addr()?.to_string();
        let server = std::thread::spawn(move || -> std::io::Result<()> {
            let (mut stream, _) = listener.accept()?;
            let mut request = [0_u8; 1024];
            if stream.read(&mut request)? == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "the probe closed before sending its request",
                ));
            }
            let body = "{\"status\":\"ready\",\"version\":\"0.1.0\"}";
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes())?;
            Ok(())
        });
        assert_eq!(
            super::probe_gateway(&endpoint),
            ProbeOutcome::Identified(GatewayIdentity {
                version: env!("CARGO_PKG_VERSION").to_string(),
                endpoint,
            })
        );
        server
            .join()
            .map_err(|_| std::io::Error::other("the readiness test server panicked"))??;
        Ok(())
    }

    #[test]
    fn a_closed_port_is_reported_as_no_listener() -> std::io::Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let endpoint = listener.local_addr()?.to_string();
        drop(listener);
        assert_eq!(super::probe_gateway(&endpoint), ProbeOutcome::NoListener);
        Ok(())
    }

    #[test]
    fn only_a_refused_connection_is_treated_as_an_empty_port() {
        assert_eq!(
            classify_connection_error(
                std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "closed"),
                TEST_ENDPOINT
            ),
            ProbeOutcome::NoListener
        );
        assert!(matches!(
            classify_connection_error(
                std::io::Error::new(std::io::ErrorKind::TimedOut, "network timeout"),
                TEST_ENDPOINT
            ),
            ProbeOutcome::Unidentified { .. }
        ));
    }

    #[test]
    fn the_readiness_response_has_a_strict_size_limit() -> std::io::Result<()> {
        let mut response = Vec::new();
        let body = vec![b'x'; MAX_PROBE_RESPONSE_BYTES];
        append_response_bytes(&mut response, &body)?;

        let error = match append_response_bytes(&mut response, b"x") {
            Err(error) => error,
            Ok(()) => {
                return Err(std::io::Error::other(
                    "the readiness response exceeded its configured size limit",
                ));
            }
        };
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(response.len(), MAX_PROBE_RESPONSE_BYTES);
        Ok(())
    }

    #[test]
    fn incomplete_or_ambiguous_http_lengths_are_not_accepted() {
        let responses: [&[u8]; 4] = [
            b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\nconnection: close\r\n\r\n{\"status\":\"ready\",\"version\":\"0.1.0\"}",
            b"HTTP/1.1 200 OK\r\ncontent-length: invalid\r\nconnection: close\r\n\r\n{\"status\":\"ready\",\"version\":\"0.1.0\"}",
            b"HTTP/1.1 200 OK\r\ncontent-length: 1\r\ncontent-length: 2\r\nconnection: close\r\n\r\nx",
            b"HTTP/1.1 200 OK\r\ncontent-length: 1\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\nx",
        ];
        for response in responses {
            assert!(matches!(
                classify_response(response, TEST_ENDPOINT),
                ProbeOutcome::Unidentified { .. }
            ));
        }
    }

    #[test]
    fn a_slow_stream_cannot_extend_the_readiness_deadline() -> std::io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let endpoint = listener.local_addr()?.to_string();
        let server = std::thread::spawn(move || -> std::io::Result<()> {
            let (mut stream, _) = listener.accept()?;
            let mut request = [0_u8; 1024];
            if stream.read(&mut request)? == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "the probe closed before sending its request",
                ));
            }
            for _ in 0..100 {
                match stream.write_all(b"x") {
                    Ok(()) => std::thread::sleep(Duration::from_millis(2)),
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::BrokenPipe
                                | std::io::ErrorKind::ConnectionAborted
                                | std::io::ErrorKind::ConnectionReset
                        ) =>
                    {
                        break;
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        });

        let mut stream = TcpStream::connect(&endpoint)?;
        let result = exchange_with_timeout(&mut stream, &endpoint, Duration::from_millis(30));
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "a slow response unexpectedly completed the exchange",
                ));
            }
        };
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        drop(stream);
        server
            .join()
            .map_err(|_| std::io::Error::other("the probe test server panicked"))??;
        Ok(())
    }

    #[test]
    fn the_desktop_version_tracks_the_workspace_version() -> Result<(), Box<dyn std::error::Error>>
    {
        // The expected gateway identity is the desktop crate version, so the
        // desktop manifest must follow the workspace it ships with.
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
        let raw = std::fs::read_to_string(&manifest)?;
        let version = raw
            .lines()
            .skip_while(|line| line.trim() != "[workspace.package]")
            .skip(1)
            .take_while(|line| !line.trim().starts_with('['))
            .find_map(|line| line.trim().strip_prefix("version"))
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .map(|rest| rest.trim().trim_matches('"').to_string());
        assert_eq!(version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        Ok(())
    }
}
  }
}
  }
}
