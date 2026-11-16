use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde_json::{json, Value};

use crate::event::TelemetryEvent;
use crate::sink::{SinkOutcome, TelemetrySink};

pub const ANALYTICS_ENDPOINT: &str = "https://api.primeintellect.ai/api/v1/agent-analytics/events";

pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Clone)]
pub struct AnalyticsSink {
    http: reqwest::Client,
    endpoint: String,
}

impl AnalyticsSink {
    #[must_use]
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self::with_timeout(endpoint, DEFAULT_REQUEST_TIMEOUT)
    }

    #[must_use]
    pub fn with_timeout(endpoint: impl Into<String>, timeout: Duration) -> Self {
        Self::with_timeout_and_builder(endpoint, timeout, reqwest::Client::builder())
    }

    #[must_use]
    pub fn with_http_builder(
        endpoint: impl Into<String>,
        http_builder: reqwest::ClientBuilder,
    ) -> Self {
        Self::with_timeout_and_builder(endpoint, DEFAULT_REQUEST_TIMEOUT, http_builder)
    }

    fn with_timeout_and_builder(
        endpoint: impl Into<String>,
        timeout: Duration,
        http_builder: reqwest::ClientBuilder,
    ) -> Self {
        let http = http_builder
            .timeout(timeout)
            .build()
            .expect("reqwest client with rustls");
        Self {
            http,
            endpoint: endpoint.into(),
        }
    }

    #[must_use]
    pub fn batch_body(install_id: &str, events: &[TelemetryEvent]) -> Value {
        json!({
            "installation_id": install_id,
            "events": events.iter().map(TelemetryEvent::to_value).collect::<Vec<_>>(),
        })
    }
}

impl TelemetrySink for AnalyticsSink {
    fn send_batch<'a>(
        &'a self,
        install_id: &'a str,
        events: Vec<TelemetryEvent>,
    ) -> Pin<Box<dyn Future<Output = SinkOutcome> + Send + 'a>> {
        Box::pin(async move {
            if events.is_empty() {
                return SinkOutcome::Sent;
            }
            let response = self
                .http
                .post(&self.endpoint)
                .header("content-type", "application/json")
                .header("user-agent", format!("prime-agent/{}", crate::version()))
                .json(&Self::batch_body(install_id, &events))
                .send()
                .await;
            match response {
                Ok(response) if response.status().is_success() => {
                    let accepted = response
                        .json::<Value>()
                        .await
                        .ok()
                        .and_then(|body| body.get("accepted").and_then(Value::as_u64));
                    if accepted == Some(0) {
                        tracing::debug!(
                            count = events.len(),
                            "telemetry batch accepted nothing, dropping"
                        );
                        SinkOutcome::Dropped
                    } else {
                        SinkOutcome::Sent
                    }
                }
                Ok(response) => {
                    tracing::debug!(
                        status = %response.status(),
                        count = events.len(),
                        "telemetry batch rejected, dropping"
                    );
                    SinkOutcome::Dropped
                }
                Err(err) => {
                    tracing::debug!(error = %err, count = events.len(), "telemetry batch send failed, dropping");
                    SinkOutcome::Dropped
                }
            }
        })
    }
}
