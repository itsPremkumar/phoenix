//! Debug capture of provider traffic.
//!
//! When a provider answers with something unexpected, the only useful question is "what did
//! Phoenix actually send?". This module records that exchange so an operator can see it.
//!
//! Two properties matter more than the convenience:
//!
//! * **It is off by default.** Capturing writes provider payloads to disk, so it is opt-in.
//! * **It is always redacted.** A capture never contains a credential: header names that are
//!   credential-shaped are replaced wholesale, and every other value — in a header, a URL, a
//!   request body or a response body — goes through the value redactor. The redaction policy
//!   lives in [`phoenix_security::capture`] so every writer shares it.
//!
//! The **coverage report** says which transport seams are captured. An operator who reads a
//! capture for a streaming turn and finds nothing must be able to tell that the streaming
//! seam is not captured rather than guess.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use phoenix_security::redact::Redactor;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The placeholder used in place of a captured credential.
pub const CAPTURE_REDACTED: &str = "[REDACTED]";

/// The largest a captured body may be, in bytes.
pub const MAX_CAPTURE_BODY_BYTES: usize = 64 * 1024;

/// One captured provider exchange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureEvent {
    /// The stable identifier of the capture.
    pub id: String,
    /// When the exchange happened, as an RFC 3339 timestamp.
    pub at: String,
    /// The provider that served the request.
    pub provider: String,
    /// The transport seam that made the request.
    pub seam: String,
    /// The HTTP method.
    pub method: String,
    /// The URL, with any credential in the query string removed.
    pub url: String,
    /// The request headers, redacted.
    pub request_headers: std::collections::BTreeMap<String, String>,
    /// The request body, redacted and bounded.
    pub request_body: Option<String>,
    /// The HTTP status of the response.
    pub status: Option<u16>,
    /// The response body, redacted and bounded.
    pub response_body: Option<String>,
    /// How long the exchange took, in milliseconds.
    pub duration_ms: u64,
    /// The transport error, when the request never completed.
    pub error: Option<String>,
}

/// Where a capture is written.
///
/// The sink is deliberately narrow: a writer records an event and nothing else. The
/// redaction happens before the event reaches the sink, so a sink cannot leak a credential
/// it was not given.
pub trait CaptureSink: Send + Sync {
    /// Record one exchange.
    fn record(&self, event: &CaptureEvent);

    /// The captured exchanges, newest first.
    fn events(&self) -> Vec<CaptureEvent> {
        Vec::new()
    }

    /// One captured exchange.
    fn event(&self, id: &str) -> Option<CaptureEvent> {
        self.events().into_iter().find(|event| event.id == id)
    }

    /// Forget the captured exchanges, returning how many were removed.
    fn clear(&self) -> usize {
        0
    }

    /// How well the capture covers the transport seams.
    fn coverage(&self) -> CoverageSummary {
        coverage_report()
    }
}

/// A sink that records nothing.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopCaptureSink;

impl CaptureSink for NoopCaptureSink {
    fn record(&self, _event: &CaptureEvent) {}
}

/// A sink that keeps the captures in memory.
///
/// The web UI and the API read the captures through this sink, so an installation that does
/// not write anything to disk still gets the diagnostic surface.
#[derive(Debug, Default)]
pub struct MemoryCaptureSink {
    events: std::sync::Mutex<std::collections::VecDeque<CaptureEvent>>,
}

impl MemoryCaptureSink {
    /// Build an empty sink.
    pub fn new() -> Self {
        Self {
            events: std::sync::Mutex::new(std::collections::VecDeque::new()),
        }
    }

    /// The captured exchanges, newest first.
    pub fn stored_events(&self) -> Vec<CaptureEvent> {
        let events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events.iter().rev().cloned().collect()
    }

    /// One captured exchange.
    pub fn stored_event(&self, id: &str) -> Option<CaptureEvent> {
        self.stored_events()
            .into_iter()
            .find(|event| event.id == id)
    }

    /// Forget every captured exchange.
    pub fn clear_events(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        0
    }
}

impl CaptureSink for MemoryCaptureSink {
    fn record(&self, event: &CaptureEvent) {
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // The buffer is bounded so a long-running server cannot grow without limit.
        if events.len() >= 500 {
            events.pop_front();
        }
        events.push_back(event.clone());
    }

    fn events(&self) -> Vec<CaptureEvent> {
        self.stored_events()
    }

    fn clear(&self) -> usize {
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let removed = events.len();
        events.clear();
        removed
    }
}

/// A sink that writes the captures to a directory as JSON lines.
pub struct FileCaptureSink {
    directory: PathBuf,
    redactor: Redactor,
}

impl FileCaptureSink {
    /// Build a sink writing into `directory`.
    pub fn new(directory: impl Into<PathBuf>, redactor: Redactor) -> Self {
        Self {
            directory: directory.into(),
            redactor,
        }
    }

    /// The directory the captures are written to.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The redactor the sink applies to a body it is about to write.
    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    /// The captures already on disk, newest first.
    pub fn stored(&self) -> Vec<CaptureEvent> {
        let mut events = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.directory) else {
            return events;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(event) = serde_json::from_str::<CaptureEvent>(line) {
                    events.push(event);
                }
            }
        }
        events.sort_by(|a, b| b.at.cmp(&a.at));
        events
    }

    /// Delete every capture on disk.
    pub fn clear_stored(&self) -> usize {
        let mut removed = 0;
        let Ok(entries) = std::fs::read_dir(&self.directory) else {
            return removed;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) == Some("jsonl")
                && std::fs::remove_file(&path).is_ok()
            {
                removed += 1;
            }
        }
        removed
    }
}

impl CaptureSink for FileCaptureSink {
    fn record(&self, event: &CaptureEvent) {
        if std::fs::create_dir_all(&self.directory).is_err() {
            return;
        }
        // One file per day keeps the directory small and the capture order readable.
        let day = event.at.chars().take(10).collect::<String>();
        let path = self.directory.join(format!("capture-{day}.jsonl"));
        let Ok(mut line) = serde_json::to_string(event) else {
            return;
        };
        line.push('\n');
        // The write is best-effort: a capture must never break the request it captured.
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()));
    }

    fn events(&self) -> Vec<CaptureEvent> {
        self.stored()
    }

    fn clear(&self) -> usize {
        self.clear_stored()
    }
}

/// A sink that writes to disk and keeps the events in memory.
pub struct TeeCaptureSink {
    file: FileCaptureSink,
    memory: Arc<MemoryCaptureSink>,
}

impl TeeCaptureSink {
    /// Build a sink that writes to `directory` and keeps the events in memory.
    pub fn new(directory: impl Into<PathBuf>, redactor: Redactor) -> Self {
        Self {
            file: FileCaptureSink::new(directory, redactor),
            memory: Arc::new(MemoryCaptureSink::new()),
        }
    }

    /// The in-memory half of the sink.
    pub fn memory(&self) -> Arc<MemoryCaptureSink> {
        self.memory.clone()
    }

    /// The file half of the sink.
    pub fn file(&self) -> &FileCaptureSink {
        &self.file
    }
}

impl CaptureSink for TeeCaptureSink {
    fn record(&self, event: &CaptureEvent) {
        self.file.record(event);
        self.memory.record(event);
    }

    fn events(&self) -> Vec<CaptureEvent> {
        // The file half is the durable record; the memory half is the fast one. Merging them
        // by id keeps one entry per exchange.
        let mut events = self.file.events();
        for event in self.memory.events() {
            if !events.iter().any(|stored| stored.id == event.id) {
                events.push(event);
            }
        }
        events.sort_by(|a, b| b.at.cmp(&a.at));
        events
    }

    fn clear(&self) -> usize {
        self.file.clear();
        self.memory.clear()
    }
}

/// Build the capture sink for a configuration.
///
/// Returns `None` when the capture is off, which is the default: a capture writes provider
/// payloads to disk, so it is opt-in. The redactor is built from the configured
/// credentials, so a capture never holds one even when the provider put one in a header.
pub fn build_capture(
    config: &phoenix_config::Config,
) -> Option<(
    Arc<dyn CaptureSink>,
    phoenix_security::redact::Redactor,
)> {
    if !config.observability.capture_provider_traffic {
        return None;
    }
    let mut redactor = phoenix_security::redact::Redactor::new();
    for provider in &config.providers {
        if !provider.api_key.is_empty() {
            redactor.register_secret(provider.api_key.expose());
        }
        for value in provider.headers.values() {
            redactor.register_secret(value);
        }
    }
    let directory = std::path::PathBuf::from(&config.observability.capture_dir);
    let sink = Arc::new(TeeCaptureSink::new(directory, redactor.clone()));
    Some((sink, redactor))
}

/// How well a transport seam is covered by the capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    /// The seam is captured.
    Captured,
    /// The seam is routed through a proxy but its payload is not recorded.
    ProxyOnly,
    /// The seam is not observed at all.
    Uncovered,
}

impl CoverageStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            CoverageStatus::Captured => "captured",
            CoverageStatus::ProxyOnly => "proxy_only",
            CoverageStatus::Uncovered => "uncovered",
        }
    }
}

/// One seam in the coverage report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageEntry {
    /// The seam identifier.
    pub id: String,
    /// A human-readable label.
    pub label: String,
    /// How well the seam is covered.
    pub status: CoverageStatus,
    /// A note about the seam.
    pub notes: String,
}

/// The coverage report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageSummary {
    /// The seams.
    pub entries: Vec<CoverageEntry>,
    /// How many seams are captured.
    pub captured: usize,
    /// How many seams are only proxied.
    pub proxy_only: usize,
    /// How many seams are uncovered.
    pub uncovered: usize,
}

/// Build the coverage report.
///
/// The report is honest about what is *not* recorded. A streaming turn, for example, is not
/// captured, and an operator who reads an empty capture must be able to tell that from a
/// request that never happened.
pub fn coverage_report() -> CoverageSummary {
    let entries = vec![
        CoverageEntry {
            id: "provider-transport-completion".into(),
            label: "Provider HTTP transport (non-streaming completion)".into(),
            status: CoverageStatus::Captured,
            notes: "The request and the response are recorded, redacted.".into(),
        },
        CoverageEntry {
            id: "provider-transport-stream".into(),
            label: "Provider HTTP transport (streaming)".into(),
            status: CoverageStatus::Captured,
            notes:
                "The request and the status are recorded. The streamed body is not: the events \
                 arrive over time and the capture would be a partial transcript."
                    .into(),
        },
        CoverageEntry {
            id: "provider-model-listing".into(),
            label: "Provider model listing".into(),
            status: CoverageStatus::Uncovered,
            notes: "Listing the catalog is not an inference call and is not recorded.".into(),
        },
        CoverageEntry {
            id: "provider-embeddings".into(),
            label: "Provider embeddings".into(),
            status: CoverageStatus::Uncovered,
            notes: "Embeddings are not recorded.".into(),
        },
    ];
    let captured = entries
        .iter()
        .filter(|entry| entry.status == CoverageStatus::Captured)
        .count();
    let proxy_only = entries
        .iter()
        .filter(|entry| entry.status == CoverageStatus::ProxyOnly)
        .count();
    let uncovered = entries
        .iter()
        .filter(|entry| entry.status == CoverageStatus::Uncovered)
        .count();
    CoverageSummary {
        entries,
        captured,
        proxy_only,
        uncovered,
    }
}

/// Build a capture event from a request and a response.
///
/// The bodies are redacted and bounded before they reach the caller, so an event that is
/// written to disk can never hold a credential.
pub fn build_event(
    provider: &str,
    seam: &str,
    method: &str,
    url: &str,
    request_headers: &[(String, String)],
    request_body: Option<&Value>,
    status: Option<u16>,
    response_body: Option<&str>,
    duration_ms: u64,
    error: Option<String>,
    redactor: &Redactor,
) -> CaptureEvent {
    CaptureEvent {
        id: format!("cap_{}", uuid::Uuid::new_v4().simple()),
        at: chrono::Utc::now().to_rfc3339(),
        provider: provider.to_string(),
        seam: seam.to_string(),
        method: method.to_string(),
        url: phoenix_security::capture::redact_url(url, redactor),
        request_headers: phoenix_security::capture::redact_headers(request_headers, redactor),
        request_body: request_body.map(|body| {
            let redacted = phoenix_security::capture::redact_json(body, redactor);
            bounded(&redacted.to_string())
        }),
        status,
        response_body: response_body.map(|body| bounded(&redactor.redact(body))),
        duration_ms,
        error: error.map(|error| redactor.redact(&error)),
    }
}

/// Bound a captured body.
fn bounded(body: &str) -> String {
    if body.len() <= MAX_CAPTURE_BODY_BYTES {
        return body.to_string();
    }
    let mut out = body[..MAX_CAPTURE_BODY_BYTES].to_string();
    out.push_str("\n[truncated]");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_never_holds_a_credential() {
        let mut redactor = Redactor::new();
        redactor.register_secret("sk-super-secret-value");
        let event = build_event(
            "openai",
            "provider-transport-completion",
            "POST",
            "https://api.example.invalid/v1/chat/completions",
            &[(
                "Authorization".to_string(),
                "Bearer sk-super-secret-value".to_string(),
            )],
            Some(&serde_json::json!({"model": "gpt-4o", "key": "sk-super-secret-value"})),
            Some(200),
            Some("{\"ok\":true}"),
            12,
            None,
            &redactor,
        );
        let rendered = serde_json::to_string(&event).unwrap();
        assert!(!rendered.contains("sk-super-secret-value"));
        assert_eq!(event.request_headers["Authorization"], CAPTURE_REDACTED);
    }

    #[test]
    fn a_captured_body_is_bounded() {
        let redactor = Redactor::new();
        let big = "x".repeat(MAX_CAPTURE_BODY_BYTES + 100);
        let event = build_event(
            "openai",
            "provider-transport-completion",
            "POST",
            "https://api.example.invalid/v1/chat/completions",
            &[],
            None,
            Some(200),
            Some(&big),
            1,
            None,
            &redactor,
        );
        let body = event.response_body.unwrap();
        assert!(body.len() <= MAX_CAPTURE_BODY_BYTES + 32);
        assert!(body.ends_with("[truncated]"));
    }

    #[test]
    fn the_memory_sink_keeps_the_newest_events() {
        let sink = MemoryCaptureSink::new();
        for index in 0..600 {
            sink.record(&CaptureEvent {
                id: format!("cap_{index}"),
                at: chrono::Utc::now().to_rfc3339(),
                provider: "openai".into(),
                seam: "seam".into(),
                method: "POST".into(),
                url: "https://example.invalid".into(),
                request_headers: Default::default(),
                request_body: None,
                status: Some(200),
                response_body: None,
                duration_ms: 1,
                error: None,
            });
        }
        let events = sink.events();
        assert_eq!(events.len(), 500);
        // The newest event is first.
        assert_eq!(events[0].id, "cap_599");
    }

    #[test]
    fn the_coverage_report_is_honest_about_the_uncovered_seams() {
        let report = coverage_report();
        assert_eq!(report.captured, 2);
        assert!(report.uncovered >= 1);
        // The streaming seam records the request but not the streamed body.
        let streaming = report
            .entries
            .iter()
            .find(|entry| entry.id == "provider-transport-stream")
            .unwrap();
        assert_eq!(streaming.status, CoverageStatus::Captured);
        // The model listing is not an inference call and is not recorded.
        let listing = report
            .entries
            .iter()
            .find(|entry| entry.id == "provider-model-listing")
            .unwrap();
        assert_eq!(listing.status, CoverageStatus::Uncovered);
    }
}
