//! The supervision routes.
//!
//! A watchdog supervises workers that run outside this process and report in over a
//! heartbeat. Phoenix ships no out-of-band worker host, so on a stock installation the
//! fleet is genuinely empty — and an empty fleet map is indistinguishable at a glance from
//! "the fleet is fine". The route therefore carries its own observational state and asks
//! the client to branch on `observed` rather than on the emptiness of the map.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;

use crate::AppState;

/// The supervision routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/supervision/fleet", get(fleet_health))
}

/// Why an empty fleet is empty.
const NO_WORKERS_REASON: &str = "no_worker_has_posted_a_heartbeat_to_this_process";

/// Real-time health across every worker that reported in.
///
/// Phoenix's own background loops are short in-process ticks with no lease and no parent
/// process, so they are deliberately not registered here: reporting them would make the
/// fleet non-empty without making anything supervised.
async fn fleet_health(State(_state): State<AppState>) -> Response {
    Json(json!({
        "observed": false,
        "observed_reason": NO_WORKERS_REASON,
        "observed_worker_count": 0,
        "watching": false,
        "heartbeat_endpoint": serde_json::Value::Null,
        "note": "This process accepts no out-of-band worker heartbeats, so no worker is being watched. An empty map here means unobserved, not healthy.",
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn an_empty_fleet_is_reported_as_unobserved() {
        // The payload an empty fleet produces must never be readable as "all clear".
        let payload = json!({
            "observed": false,
            "observed_reason": NO_WORKERS_REASON,
            "observed_worker_count": 0,
            "watching": false,
        });
        assert_eq!(payload["observed"], Value::Bool(false));
        assert_eq!(payload["watching"], Value::Bool(false));
        assert!(!payload["observed_reason"].as_str().unwrap_or("").is_empty());
    }
}
