use serde_json::Value;

/// Contract for encoding a memory value into the Episodic replay buffer substrate.
pub trait ReplayBufferEncoderTrait {
    /// Encode a record value into this representation's native form.
    fn encode(&self, value: &Value) -> Value;
    /// Decode back to a generic value.
    fn decode(&self, encoded: &Value) -> Value;
}

/// Default Episodic replay buffer encoder.
#[derive(Clone, Debug, Default)]
pub struct ReplayBufferEncoder;

impl ReplayBufferEncoderTrait for ReplayBufferEncoder {
    fn encode(&self, value: &Value) -> Value {
        // Substrate-specific encoding would happen here; default is pass-through.
        value.clone()
    }
    fn decode(&self, encoded: &Value) -> Value {
        encoded.clone()
    }
}
