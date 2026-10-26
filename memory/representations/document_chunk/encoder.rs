use serde_json::Value;

/// Contract for encoding a memory value into the Document / chunk (RAG) substrate.
pub trait DocumentChunkEncoderTrait {
    /// Encode a record value into this representation's native form.
    fn encode(&self, value: &Value) -> Value;
    /// Decode back to a generic value.
    fn decode(&self, encoded: &Value) -> Value;
}

/// Default Document / chunk (RAG) encoder.
#[derive(Clone, Debug, Default)]
pub struct DocumentChunkEncoder;

impl DocumentChunkEncoderTrait for DocumentChunkEncoder {
    fn encode(&self, value: &Value) -> Value {
        // Substrate-specific encoding would happen here; default is pass-through.
        value.clone()
    }
    fn decode(&self, encoded: &Value) -> Value {
        encoded.clone()
    }
}
