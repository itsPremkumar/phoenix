//! Probabilistic / bloom representation (Count-min / bloom for dedup and 'seen before'.).
mod encoder;
mod plugin;

pub use encoder::{ BloomEncoder, BloomEncoderTrait };
pub use plugin::BloomPlugin;
