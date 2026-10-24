//! The tool progress relay.
//!
//! Ported from Hermes Agent's `agent/tool_progress_relay.py` (MIT, © 2026 Nous
//! Research). A long-running tool that reports progress — today the MCP
//! `notifications/progress` a server emits while a call is in flight — becomes a
//! live `tool.progress` run event the surfaces can stream, instead of silence
//! until the call returns.
//!
//! The contract:
//!
//! * The payload shape is `{tool_id, name, progress, total, percent, message}`,
//!   with `percent` the clamped, rounded share when a total is known.
//! * Emissions are throttled per call to one every 0.5 s. The first emission
//!   and the "done" one (`total > 0` and `progress >= total`) always pass.
//! * A failing sink never fails the tool: relay errors are swallowed, because
//!   a UI that cannot keep up must not break the work it is showing.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use phoenix_mcp::ProgressEvent;
use serde_json::{json, Value};

/// The event kind the relay emits.
pub const TOOL_PROGRESS_EVENT: &str = "tool.progress";

/// The minimum spacing between two throttled emissions for one call.
const MIN_INTERVAL: Duration = Duration::from_millis(500);

/// Build the event payload for one progress notification. The shape is the
/// upstream contract, so every surface reads the same fields.
pub fn tool_progress_payload(
    name: Option<&str>,
    message: Option<&str>,
    token: &Value,
    progress: f64,
    total: Option<f64>,
) -> Value {
    let percent = total
        .filter(|total| *total > 0.0)
        .map(|total| ((progress / total).clamp(0.0, 1.0) * 100.0).round() as i64);
    json!({
        "tool_id": token.to_string(),
        "name": name.unwrap_or_default(),
        "progress": progress,
        "total": total,
        "percent": percent,
        "message": message,
    })
}

/// Whether an emission passes the throttle: the first per call, the done
/// report, and then at most one every 0.5 s.
pub fn passes_throttle(
    last: Option<Instant>,
    progress: f64,
    total: Option<f64>,
) -> bool {
    let done = total.is_some_and(|total| total > 0.0 && progress >= total);
    match last {
        None => true,
        Some(last) => done || last.elapsed() >= MIN_INTERVAL,
    }
}

/// The per-call throttle state for one relay.
#[derive(Default)]
pub struct ThrottleState {
    last: HashMap<String, Instant>,
}

impl ThrottleState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Check and stamp one emission. The key is the progress token, so two
    /// concurrent calls throttle independently.
    pub fn admit(&mut self, key: &str, progress: f64, total: Option<f64>) -> bool {
        let last = self.last.get(key).copied();
        if passes_throttle(last, progress, total) {
            self.last.insert(key.to_string(), Instant::now());
            true
        } else {
            false
        }
    }
}

/// One relayed notification, ready to append as a run event.
pub struct RelayedProgress {
    pub payload: Value,
}

/// Admit one MCP progress notification against the throttle, returning the
/// event payload when it passes.
pub fn relay(
    state: &mut ThrottleState,
    event: &ProgressEvent,
    name: Option<&str>,
) -> Option<RelayedProgress> {
    let key = event.progress_token.to_string();
    if !state.admit(&key, event.progress, event.total) {
        return None;
    }
    Some(RelayedProgress {
        payload: tool_progress_payload(
            name,
            event.message.as_deref(),
            &event.progress_token,
            event.progress,
            event.total,
        ),
    })
}

/// Stops the relay task when the turn ends. The registry keeps the sink alive
/// across turns, so without the guard the task would wait on a channel that
/// never closes for the lifetime of the server connections.
pub struct RelayGuard(pub tokio::task::JoinHandle<()>);

impl Drop for RelayGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(progress: f64, total: Option<f64>) -> ProgressEvent {
        ProgressEvent {
            progress_token: json!(7),
            progress,
            total,
            message: Some("working".into()),
        }
    }

    #[test]
    fn the_first_and_done_emissions_pass_and_the_rest_throttle() {
        let mut state = ThrottleState::new();
        assert!(relay(&mut state, &event(0.0, Some(10.0)), Some("mcp.x.y")).is_some());

        // Within 0.5 s of the last admitted emission: dropped.
        assert!(relay(&mut state, &event(1.0, Some(10.0)), None).is_none());
        // The done report always passes, even inside the window.
        assert!(relay(&mut state, &event(10.0, Some(10.0)), None).is_some());

        // The pure predicate agrees with the state machine: nothing admitted
        // yet, a done report, and an ordinary report after the window.
        assert!(passes_throttle(None, 1.0, Some(10.0)));
        assert!(passes_throttle(
            Some(Instant::now()),
            10.0,
            Some(10.0)
        ));
        assert!(passes_throttle(
            Some(Instant::now() - Duration::from_millis(600)),
            5.0,
            Some(10.0)
        ));
        assert!(!passes_throttle(Some(Instant::now()), 5.0, Some(10.0)));
        let _ = Duration::from_millis(0);
    }

    #[test]
    fn the_payload_carries_the_upstream_shape() {
        let payload = tool_progress_payload(
            Some("mcp.search.query"),
            Some("page 2"),
            &json!(7),
            5.0,
            Some(10.0),
        );
        assert_eq!(payload["tool_id"], json!("7"));
        assert_eq!(payload["name"], json!("mcp.search.query"));
        assert_eq!(payload["progress"], json!(5.0));
        assert_eq!(payload["total"], json!(10.0));
        assert_eq!(payload["percent"], json!(50));
        assert_eq!(payload["message"], json!("page 2"));

        // No total: the percent is absent, not guessed.
        let payload = tool_progress_payload(None, None, &json!(1), 3.0, None);
        assert_eq!(payload["percent"], Value::Null);
        assert_eq!(payload["name"], json!(""));
    }

    #[test]
    fn concurrent_calls_throttle_independently() {
        let mut state = ThrottleState::new();
        let mut first = event(0.0, None);
        first.progress_token = json!("a");
        let mut second = event(0.0, None);
        second.progress_token = json!("b");
        assert!(relay(&mut state, &first, None).is_some());
        assert!(relay(&mut state, &second, None).is_some());
        // Both are over their own budget now.
        assert!(relay(&mut state, &first, None).is_none());
        assert!(relay(&mut state, &second, None).is_none());
    }
}
