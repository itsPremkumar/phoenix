use serde_json::Value;

/// Contract for encoding a memory value into the Provenance / trace substrate.
pub trait ProvenanceTraceEncoderTrait {
    /// Encode a record value into this representation's native form.
    fn encode(&self, value: &Value) -> Value;
    /// Decode back to a generic value.
    fn decode(&self, encoded: &Value) -> Value;
}

/// Default Provenance / trace encoder.
#[derive(Clone, Debug, Default)]
pub struct ProvenanceTraceEncoder;

impl ProvenanceTraceEncoderTrait for ProvenanceTraceEncoder {
    fn encode(&self, value: &Value) -> Value {
        // Substrate-specific encoding would happen here; default is pass-through.
        value.clone()
    }
    fn decode(&self, encoded: &Value) -> Value {
        encoded.clone()
    }
}
