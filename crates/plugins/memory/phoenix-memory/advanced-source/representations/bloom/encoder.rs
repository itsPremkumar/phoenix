use serde_json::Value;

/// Contract for encoding a memory value into the Probabilistic / bloom substrate.
pub trait BloomEncoderTrait {
    /// Encode a record value into this representation's native form.
    fn encode(&self, value: &Value) -> Value;
    /// Decode back to a generic value.
    fn decode(&self, encoded: &Value) -> Value;
}

/// Default Probabilistic / bloom encoder.
#[derive(Clone, Debug, Default)]
pub struct BloomEncoder;

impl BloomEncoderTrait for BloomEncoder {
    fn encode(&self, value: &Value) -> Value {
        // Substrate-specific encoding would happen here; default is pass-through.
        value.clone()
    }
    fn decode(&self, encoded: &Value) -> Value {
        encoded.clone()
    }
}
