//! Tri-temporal representation (observed_at / known_at / valid_from–valid_to.).
mod encoder;
mod plugin;

pub use encoder::{ TriTemporalEncoder, TriTemporalEncoderTrait };
pub use plugin::TriTemporalPlugin;
