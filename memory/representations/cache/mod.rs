//! Cache representation (Semantic / response cache, KV result cache.).
mod encoder;
mod plugin;

pub use encoder::{ CacheEncoder, CacheEncoderTrait };
pub use plugin::CachePlugin;
