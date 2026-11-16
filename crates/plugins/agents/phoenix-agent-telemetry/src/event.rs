use serde::Serialize;
use serde_json::{json, Value};

use crate::properties::Properties;
use crate::time::EpochMs;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TelemetryEvent {
    pub id: String,
    pub name: String,
    pub timestamp_ms: u64,
    pub properties: Properties,
}

impl TelemetryEvent {
    pub fn new(name: impl Into<String>, properties: Properties) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            timestamp_ms: EpochMs::now().0,
            properties,
        }
    }

    #[must_use]
    pub fn timestamp_iso8601(&self) -> String {
        EpochMs(self.timestamp_ms).iso8601()
    }

    pub(crate) fn wire_size_estimate(&self) -> usize {
        serde_json::to_string(&self.to_value()).map_or(0, |text| text.len())
    }

    pub(crate) fn to_value(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "timestamp": self.timestamp_iso8601(),
            "properties": Value::Object(self.properties.to_map().clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_value_shape() {
        let mut properties = Properties::new();
        properties.set("outcome", serde_json::Value::from("success"));
        let event = TelemetryEvent::new("agent run completed", properties);
        let value = event.to_value();
        assert_eq!(value["name"], "agent run completed");
        assert_eq!(value["properties"]["outcome"], "success");
        assert!(value["timestamp"].as_str().unwrap().ends_with('Z'));
    }
}
