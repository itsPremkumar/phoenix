//! Graph / relational representation (Knowledge graph, typed edges, multi-hop traversal.).
mod encoder;
mod plugin;

pub use encoder::{ GraphEncoder, GraphEncoderTrait };
pub use plugin::GraphPlugin;
