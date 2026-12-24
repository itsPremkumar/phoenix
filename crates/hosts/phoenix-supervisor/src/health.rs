use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    Healthy,
    Starting,
    Degraded,
    Unreachable,
}

impl HealthState {
    pub fn as_str(&self) -> &'static str {
        match self {
            HealthState::Healthy => "healthy",
            HealthState::Starting => "starting",
            HealthState::Degraded => "degraded",
            HealthState::Unreachable => "unreachable",
        }
    }

    pub fn is_healthy(&self) -> bool {
        matches!(self, HealthState::Healthy)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    pub state: HealthState,
    pub checked_at: chrono::DateTime<chrono::Utc>,
    pub latency_ms: u64,
    pub status_code: Option<u16>,
    pub route: String,
    pub detail: String,
}

impl HealthReport {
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

#[derive(Debug, Clone)]
pub struct HealthProbe {
    client: reqwest::Client,
    base_url: String,
    token: Option<String>,
}

impl HealthProbe {
    pub fn new(base_url: &str, timeout: Duration, token: Option<String>) -> Result<Self, String> {
        let base_url = base_url.trim().trim_end_matches('/');
        let parsed_url = reqwest::Url::parse(base_url)
            .map_err(|error| format!("the health probe base URL is invalid: {error}"))?;
        if !matches!(parsed_url.scheme(), "http" | "https") {
            return Err("the health probe base URL must use HTTP or HTTPS".to_string());
        }
        if parsed_url.query().is_some() || parsed_url.fragment().is_some() {
            return Err(
                "the health probe base URL must not contain a query or fragment".to_string(),
            );
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(timeout)
            .connect_timeout(timeout)
            .build()
            .map_err(|error| format!("the health probe could not be built: {error}"))?;
        Ok(Self {
            client,
            base_url: base_url.to_string(),
            token,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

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
                let code = status.as_u16();
                let body = match response.text().await {
                    Ok(body) => body,
                    Err(error) => {
                        return HealthReport {
                            state: if status.is_success() {
                                HealthState::Healthy
                            } else {
                                HealthState::Degraded
                            },
                            checked_at: chrono::Utc::now(),
                            latency_ms: started.elapsed().as_millis() as u64,
                            status_code: Some(code),
                            route: route.to_string(),
                            detail: format!("the server response body could not be read: {error}"),
                        };
                    }
                };
                let latency_ms = started.elapsed().as_millis() as u64;
                let state = response_state(status, &body);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_probe_rejects_invalid_or_non_http_endpoints() {
        assert!(HealthProbe::new("not an endpoint", Duration::from_secs(1), None).is_err());
        assert!(HealthProbe::new("ftp://localhost", Duration::from_secs(1), None).is_err());
        assert!(HealthProbe::new(
            "http://localhost:8000?token=hidden",
            Duration::from_secs(1),
            None
        )
        .is_err());
        assert!(HealthProbe::new("http://localhost:8000", Duration::from_secs(1), None).is_ok());
        assert!(HealthProbe::new(" http://localhost:8000/ ", Duration::from_secs(1), None).is_ok());
    }
}

fn summarize(body: &str, status: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return format!("the server answered {status}");
    }
    let short: String = trimmed.chars().take(200).collect();
    format!("{status}: {short}")
}

fn response_state(status: reqwest::StatusCode, body: &str) -> HealthState {
    if status.is_success() {
        return HealthState::Healthy;
    }
    if status == reqwest::StatusCode::SERVICE_UNAVAILABLE
        && serde_json::from_str::<serde_json::Value>(body).is_ok_and(|payload| {
            payload.get("status").and_then(serde_json::Value::as_str) == Some("starting")
                && payload.get("ready").and_then(serde_json::Value::as_bool) == Some(false)
        })
    {
        return HealthState::Starting;
    }
    HealthState::Degraded
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_healthy_state_is_the_only_one_that_is_healthy() {
        assert!(HealthState::Healthy.is_healthy());
        assert!(!HealthState::Starting.is_healthy());
        assert!(!HealthState::Degraded.is_healthy());
        assert!(!HealthState::Unreachable.is_healthy());
    }

    #[test]
    fn the_labels_are_stable() {
        assert_eq!(HealthState::Healthy.as_str(), "healthy");
        assert_eq!(HealthState::Starting.as_str(), "starting");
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

    #[test]
    fn explicit_startup_readiness_is_distinct_from_dependency_failure() {
        assert_eq!(
            response_state(
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                r#"{"status":"starting","ready":false}"#,
            ),
            HealthState::Starting
        );
        assert_eq!(
            response_state(
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                r#"{"error":"database unavailable"}"#,
            ),
            HealthState::Degraded
        );
        assert_eq!(
            response_state(reqwest::StatusCode::OK, r#"{"status":"ok"}"#),
            HealthState::Healthy
        );
    }
}
