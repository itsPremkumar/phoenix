//! Vector / embedding representation (Dense embeddings + ANN (HNSW/DISKANN) for similarity.).
mod encoder;
mod plugin;

pub use encoder::{ VectorEncoder, VectorEncoderTrait };
pub use plugin::VectorPlugin;
