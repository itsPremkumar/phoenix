use serde_json::Value;

/// Contract for encoding a memory value into the Key–value / slot substrate.
pub trait KeyValueEncoderTrait {
    /// Encode a record value into this representation's native form.
    fn encode(&self, value: &Value) -> Value;
    /// Decode back to a generic value.
    fn decode(&self, encoded: &Value) -> Value;
}

/// Default Key–value / slot encoder.
#[derive(Clone, Debug, Default)]
pub struct KeyValueEncoder;

impl KeyValueEncoderTrait for KeyValueEncoder {
    fn encode(&self, value: &Value) -> Value {
        // Substrate-specific encoding would happen here; default is pass-through.
        value.clone()
    }
    fn decode(&self, encoded: &Value) -> Value {
        encoded.clone()
    }
}
