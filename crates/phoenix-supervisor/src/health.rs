//! The health probe.
//!
//! The supervisor watches a server over HTTP. The probe has to answer one question —
//! *is this server still able to do its job?* — and it has to answer it without the
//! credential the API usually demands, because a probe that needs a secret is a probe
//! that stops working the day the secret is rotated.
//!
//! The probe therefore prefers the readiness route, which is deliberately reachable
//! without a token, and falls back to the health route for an older server.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// What the probe found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    /// The server answered, and it says it is able to work.
    Healthy,
    /// The server answered, and it says it cannot work.
    Degraded,
    /// The server did not answer at all.
    Unreachable,
}

impl HealthState {
    /// The stable label used in reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            HealthState::Healthy => "healthy",
            HealthState::Degraded => "degraded",
            HealthState::Unreachable => "unreachable",
        }
    }

    /// Whether the server is able to work.
    pub fn is_healthy(&self) -> bool {
        matches!(self, HealthState::Healthy)
    }
}

/// The result of one probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    /// What the probe found.
    pub state: HealthState,
    /// When the probe ran.
    pub checked_at: chrono::DateTime<chrono::Utc>,
    /// How long the probe took, in milliseconds.
    pub latency_ms: u64,
    /// The status code the server answered with, when it answered at all.
    pub status_code: Option<u16>,
    /// The route the probe used.
    pub route: String,
    /// What the server said, when it said something.
    pub detail: String,
}

impl HealthReport {
    /// A report for a server that could not be reached.
    pub fn unreachable(route: &str, detail: impl Into<String>) -> Self {
        Self {
            state: HealthState::Unreachable,
            checked_at: chrono::Utc::now(),
            latency_ms: 0,
            status_code: None,
            route: route.to_string(),
            detail: detail.into(),
        }
    }
}

/// The probe itself.
#[derive(Debug, Clone)]
pub struct HealthProbe {
    client: reqwest::Client,
    base_url: String,
    token: Option<String>,
}

impl HealthProbe {
    /// Build a probe for a base URL.
    ///
    /// The token is sent when there is one. It is not required: the readiness route
    /// answers without it, and a probe that works without a credential is a probe that
    /// keeps working.
    pub fn new(base_url: &str, timeout: Duration, token: Option<String>) -> Result<Self, String> {
        // Phoenix only ever binds to loopback, so this probe always talks to a
        // private listener on this machine. A default reqwest client honours
        // HTTP_PROXY / ALL_PROXY from the environment and would send the request
        // to a proxy that cannot reach 127.0.0.1 of this host. The probe would
        // then report "unreachable" and the supervisor would restart a healthy
        // server. Never proxy a loopback health check.
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(timeout)
            .connect_timeout(timeout)
            .build()
            .map_err(|error| format!("the health probe could not be built: {error}"))?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            token,
        })
    }

    /// The base URL the probe talks to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Run one probe.
    ///
    /// The readiness route is tried first. A server that does not have it answers `404`,
    /// and the probe falls back to the health route, so the probe works against a server
    /// that predates the route.
    pub async fn probe(&self) -> HealthReport {
        let report = self.probe_route("/api/ready").await;
        if report.status_code == Some(404) {
            return self.probe_route("/api/health").await;
        }
        if report.state == HealthState::Unreachable {
            let live = self.probe_route("/api/live").await;
            if live.state == HealthState::Healthy {
                return live;
            }
        }
        report
    }

    /// Probe one route.
    async fn probe_route(&self, route: &str) -> HealthReport {
        let started = std::time::Instant::now();
        let url = format!("{}{route}", self.base_url);
        let mut request = self.client.get(&url);
        if let Some(token) = &self.token {
            if !token.is_empty() {
                request = request.bearer_auth(token);
            }
        }
        match request.send().await {
            Ok(response) => {
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                let latency_ms = started.elapsed().as_millis() as u64;
                let code = status.as_u16();
                let state = if status.is_success() {
                    HealthState::Healthy
                } else {
                    HealthState::Degraded
                };
                HealthReport {
                    state,
                    checked_at: chrono::Utc::now(),
                    latency_ms,
                    status_code: Some(code),
                    route: route.to_string(),
                    detail: summarize(&body, status.as_str()),
                }
            }
            Err(error) => HealthReport {
                state: HealthState::Unreachable,
                checked_at: chrono::Utc::now(),
                latency_ms: started.elapsed().as_millis() as u64,
                status_code: None,
                route: route.to_string(),
                detail: error.to_string(),
            },
        }
    }
}

/// The short form of a body, for a report that a human reads.
fn summarize(body: &str, status: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return format!("the server answered {status}");
    }
    let short: String = trimmed.chars().take(200).collect();
    format!("{status}: {short}")
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_healthy_state_is_the_only_one_that_is_healthy() {
        assert!(HealthState::Healthy.is_healthy());
        assert!(!HealthState::Degraded.is_healthy());
        assert!(!HealthState::Unreachable.is_healthy());
    }

    #[test]
    fn the_labels_are_stable() {
        assert_eq!(HealthState::Healthy.as_str(), "healthy");
        assert_eq!(HealthState::Degraded.as_str(), "degraded");
        assert_eq!(HealthState::Unreachable.as_str(), "unreachable");
    }

    #[test]
    fn an_empty_body_is_summarised_by_the_status() {
        let summary = summarize("", "200 OK");
        assert!(summary.contains("200 OK"));
    }

    #[test]
    fn a_long_body_is_truncated() {
        let body = "x".repeat(1000);
        let summary = summarize(&body, "503 Service Unavailable");
        assert!(summary.len() < 300);
    }
}
