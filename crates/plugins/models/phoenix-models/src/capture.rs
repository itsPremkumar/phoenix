use std::path::{Path, PathBuf};
use std::sync::Arc;

use phoenix_security::redact::Redactor;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CAPTURE_REDACTED: &str = "[REDACTED]";

pub const MAX_CAPTURE_BODY_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureEvent {
    pub id: String,
    pub at: String,
    pub provider: String,
    pub seam: String,
    pub method: String,
    pub url: String,
    pub request_headers: std::collections::BTreeMap<String, String>,
    pub request_body: Option<String>,
    pub status: Option<u16>,
    pub response_body: Option<String>,
    pub duration_ms: u64,
    pub error: Option<String>,
}

pub trait CaptureSink: Send + Sync {
    fn record(&self, event: &CaptureEvent);

    fn events(&self) -> Vec<CaptureEvent> {
        Vec::new()
    }

    fn event(&self, id: &str) -> Option<CaptureEvent> {
        self.events().into_iter().find(|event| event.id == id)
    }

    fn clear(&self) -> usize {
        0
    }

    fn coverage(&self) -> CoverageSummary {
        coverage_report()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopCaptureSink;

impl CaptureSink for NoopCaptureSink {
    fn record(&self, _event: &CaptureEvent) {}
}

#[derive(Debug, Default)]
pub struct MemoryCaptureSink {
    events: std::sync::Mutex<std::collections::VecDeque<CaptureEvent>>,
}

impl MemoryCaptureSink {
    pub fn new() -> Self {
        Self {
            events: std::sync::Mutex::new(std::collections::VecDeque::new()),
        }
    }

    pub fn stored_events(&self) -> Vec<CaptureEvent> {
        let events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events.iter().rev().cloned().collect()
    }

    pub fn stored_event(&self, id: &str) -> Option<CaptureEvent> {
        self.stored_events()
            .into_iter()
            .find(|event| event.id == id)
    }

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

pub struct FileCaptureSink {
    directory: PathBuf,
    redactor: Redactor,
}

impl FileCaptureSink {
    pub fn new(directory: impl Into<PathBuf>, redactor: Redactor) -> Self {
        Self {
            directory: directory.into(),
            redactor,
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }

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
        let day = event.at.chars().take(10).collect::<String>();
        let path = self.directory.join(format!("capture-{day}.jsonl"));
        let Ok(mut line) = serde_json::to_string(event) else {
            return;
        };
        line.push('\n');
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

pub struct TeeCaptureSink {
    file: FileCaptureSink,
    memory: Arc<MemoryCaptureSink>,
}

impl TeeCaptureSink {
    pub fn new(directory: impl Into<PathBuf>, redactor: Redactor) -> Self {
        Self {
            file: FileCaptureSink::new(directory, redactor),
            memory: Arc::new(MemoryCaptureSink::new()),
        }
    }

    pub fn memory(&self) -> Arc<MemoryCaptureSink> {
        self.memory.clone()
    }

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

pub fn build_capture(
    config: &phoenix_config::Config,
) -> Option<(Arc<dyn CaptureSink>, phoenix_security::redact::Redactor)> {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    Captured,
    ProxyOnly,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageEntry {
    pub id: String,
    pub label: String,
    pub status: CoverageStatus,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageSummary {
    pub entries: Vec<CoverageEntry>,
    pub captured: usize,
    pub proxy_only: usize,
    pub uncovered: usize,
}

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
            notes: "The request and the status are recorded. The streamed body is not: the events \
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

#[derive(Debug)]
pub struct CaptureEventInput<'a> {
    pub provider: &'a str,
    pub seam: &'a str,
    pub method: &'a str,
    pub url: &'a str,
    pub request_headers: &'a [(String, String)],
    pub request_body: Option<&'a Value>,
    pub status: Option<u16>,
    pub response_body: Option<&'a str>,
    pub duration_ms: u64,
    pub error: Option<String>,
}

pub fn build_event(input: CaptureEventInput<'_>, redactor: &Redactor) -> CaptureEvent {
    CaptureEvent {
        id: format!("cap_{}", uuid::Uuid::new_v4().simple()),
        at: chrono::Utc::now().to_rfc3339(),
        provider: input.provider.to_string(),
        seam: input.seam.to_string(),
        method: input.method.to_string(),
        url: phoenix_security::capture::redact_url(input.url, redactor),
        request_headers: phoenix_security::capture::redact_headers(input.request_headers, redactor),
        request_body: input.request_body.map(|body| {
            let redacted = phoenix_security::capture::redact_json(body, redactor);
            bounded(&redacted.to_string())
        }),
        status: input.status,
        response_body: input
            .response_body
            .map(|body| bounded(&redactor.redact(body))),
        duration_ms: input.duration_ms,
        error: input.error.map(|error| redactor.redact(&error)),
    }
}

fn bounded(body: &str) -> String {
    if body.len() <= MAX_CAPTURE_BODY_BYTES {
        return body.to_string();
    }
    // Byte-offset truncation must land on a char boundary: a provider can
    // stream multi-byte UTF-8 (CJK/emoji tool results) whose 64 KiB byte
    // offset splits a sequence, and `body[..N]` would panic the request
    // path (audit R-01).
    let mut end = MAX_CAPTURE_BODY_BYTES.min(body.len());
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = body[..end].to_string();
    out.push_str("\n[truncated]");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Audit R-01: the byte cap must truncate on a char boundary. A body of
    /// repeated 5-byte "a🦀" units puts byte 65,536 one byte into an emoji —
    /// the old `body[..MAX]` slice panicked there.
    #[test]
    fn bounded_truncates_on_a_char_boundary_with_multibyte_content() {
        let body = "a🦀".repeat(20_000); // 100,000 bytes, crosses the cap mid-codepoint
        let out = bounded(&body);
        assert!(out.starts_with('a'));
        assert!(out.ends_with("[truncated]"));
        assert!(out.len() <= MAX_CAPTURE_BODY_BYTES + "\n[truncated]".len());
        // The truncation point itself is valid UTF-8 by construction: the
        // assert above would have panicked mid-slice otherwise.
    }

    #[test]
    fn a_capture_never_holds_a_credential() {
        let mut redactor = Redactor::new();
        redactor.register_secret("sk-super-secret-value");
        let request_body = serde_json::json!({"model": "gpt-4o", "key": "sk-super-secret-value"});
        let event = build_event(
            CaptureEventInput {
                provider: "openai",
                seam: "provider-transport-completion",
                method: "POST",
                url: "https://api.example.invalid/v1/chat/completions",
                request_headers: &[(
                    "Authorization".to_string(),
                    "Bearer sk-super-secret-value".to_string(),
                )],
                request_body: Some(&request_body),
                status: Some(200),
                response_body: Some("{\"ok\":true}"),
                duration_ms: 12,
                error: None,
            },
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
            CaptureEventInput {
                provider: "openai",
                seam: "provider-transport-completion",
                method: "POST",
                url: "https://api.example.invalid/v1/chat/completions",
                request_headers: &[],
                request_body: None,
                status: Some(200),
                response_body: Some(&big),
                duration_ms: 1,
                error: None,
            },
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
        assert_eq!(events[0].id, "cap_599");
    }

    #[test]
    fn the_coverage_report_is_honest_about_the_uncovered_seams() {
        let report = coverage_report();
        assert_eq!(report.captured, 2);
        assert!(report.uncovered >= 1);
        let streaming = report
            .entries
            .iter()
            .find(|entry| entry.id == "provider-transport-stream")
            .unwrap();
        assert_eq!(streaming.status, CoverageStatus::Captured);
        let listing = report
            .entries
            .iter()
            .find(|entry| entry.id == "provider-model-listing")
            .unwrap();
        assert_eq!(listing.status, CoverageStatus::Uncovered);
    }
}
