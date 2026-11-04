//! Key–value / slot representation (Scratchpad, named slots, parameter stores.).
mod encoder;
mod plugin;

pub use encoder::{ KeyValueEncoder, KeyValueEncoderTrait };
pub use plugin::KeyValuePlugin;
