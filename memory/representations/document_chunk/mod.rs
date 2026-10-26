//! Document / chunk (RAG) representation (Passages and retrieved context windows.).
mod encoder;
mod plugin;

pub use encoder::{ DocumentChunkEncoder, DocumentChunkEncoderTrait };
pub use plugin::DocumentChunkPlugin;
