use std::collections::HashMap;
use std::time::{Duration, Instant};

use phoenix_mcp::ProgressEvent;
use serde_json::{json, Value};

pub const TOOL_PROGRESS_EVENT: &str = "tool.progress";

const MIN_INTERVAL: Duration = Duration::from_millis(500);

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

#[derive(Default)]
pub struct ThrottleState {
    last: HashMap<String, Instant>,
}

impl ThrottleState {
    pub fn new() -> Self {
        Self::default()
    }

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

pub struct RelayedProgress {
    pub payload: Value,
}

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

        assert!(relay(&mut state, &event(1.0, Some(10.0)), None).is_none());
        assert!(relay(&mut state, &event(10.0, Some(10.0)), None).is_some());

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
        assert!(relay(&mut state, &first, None).is_none());
        assert!(relay(&mut state, &second, None).is_none());
    }
}
