use serde_json::Value;

/// Contract for encoding a memory value into the Vector / embedding substrate.
pub trait VectorEncoderTrait {
    /// Encode a record value into this representation's native form.
    fn encode(&self, value: &Value) -> Value;
    /// Decode back to a generic value.
    fn decode(&self, encoded: &Value) -> Value;
}

/// Default Vector / embedding encoder.
#[derive(Clone, Debug, Default)]
pub struct VectorEncoder;

impl VectorEncoderTrait for VectorEncoder {
    fn encode(&self, value: &Value) -> Value {
        // Substrate-specific encoding would happen here; default is pass-through.
        value.clone()
    }
    fn decode(&self, encoded: &Value) -> Value {
        encoded.clone()
    }
}
