//! Episodic replay buffer representation (Trajectories for reflection / fine-tuning.).
mod encoder;
mod plugin;

pub use encoder::{ ReplayBufferEncoder, ReplayBufferEncoderTrait };
pub use plugin::ReplayBufferPlugin;
