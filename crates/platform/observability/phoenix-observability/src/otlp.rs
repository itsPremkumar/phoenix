//! Best-effort OTLP/HTTP JSON export of run and tool metrics.
//!
//! The export is off by default, bounded, and never blocks a run: a failed export is
//! logged and dropped.

use std::time::Duration;

use serde_json::{json, Value};

/// One exported measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportRecord {
    pub name: String,
    pub value: f64,
    pub attributes: Vec<(String, String)>,
}

impl ExportRecord {
    pub fn new(name: impl Into<String>, value: f64) -> Self {
        Self {
            name: name.into(),
            value,
            attributes: Vec::new(),
        }
    }

    pub fn with_attribute(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.attributes.push((key.into(), value.into()));
        self
    }
}

/// The exporter configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exporter {
    endpoint: String,
    timeout: Duration,
    max_records: usize,
}

impl Exporter {
    /// Build an exporter for an OTLP/HTTP JSON endpoint.
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            timeout: Duration::from_secs(5),
            max_records: 1000,
        }
    }

    /// The endpoint the exporter posts to.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Build the OTLP/HTTP JSON payload for a batch of records.
    pub fn payload(&self, records: &[ExportRecord]) -> Value {
        let metrics: Vec<Value> = records
            .iter()
            .take(self.max_records)
            .map(|record| {
                let attributes: Vec<Value> = record
                    .attributes
                    .iter()
                    .map(|(key, value)| json!({"key": key, "value": {"stringValue": value}}))
                    .collect();
                json!({
                    "name": record.name,
                    "unit": "1",
                    "sum": {
                        "dataPoints": [{
                            "asDouble": record.value,
                            "attributes": attributes,
                        }],
                        "aggregationTemporality": 2,
                        "isMonotonic": true,
                    },
                })
            })
            .collect();
        json!({
            "resourceMetrics": [{
                "scopeMetrics": [{
                    "scope": { "name": "phoenix" },
                    "metrics": metrics,
                }],
            }],
        })
    }

    /// Post a batch of records. The export is best-effort: an error is returned to the
    /// caller, which logs it and carries on.
    pub async fn export(&self, records: &[ExportRecord]) -> Result<(), String> {
        if records.is_empty() {
            return Ok(());
        }
        let payload = self.payload(records);
        let client = reqwest::Client::builder()
            .timeout(self.timeout)
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .post(&self.endpoint)
            .json(&payload)
            .send()
            .await
            .map_err(|error| format!("the metrics export failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "the metrics endpoint answered with status {}",
                response.status().as_u16()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_payload_is_otlp_shaped_and_bounded() {
        let exporter = Exporter::new("http://127.0.0.1:4318/v1/metrics");
        let records: Vec<ExportRecord> = (0..5)
            .map(|index| {
                ExportRecord::new("phoenix.runs", index as f64)
                    .with_attribute("run", format!("run_{index}"))
            })
            .collect();
        let payload = exporter.payload(&records);
        let metrics = payload["resourceMetrics"][0]["scopeMetrics"][0]["metrics"]
            .as_array()
            .unwrap();
        assert_eq!(metrics.len(), 5);
        assert_eq!(metrics[0]["name"], "phoenix.runs");
        assert_eq!(
            metrics[0]["sum"]["dataPoints"][0]["attributes"][0]["key"],
            "run"
        );
    }
}
