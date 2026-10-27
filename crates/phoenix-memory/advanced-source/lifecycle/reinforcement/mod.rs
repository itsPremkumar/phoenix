//! Reinforcement: strengthen records whose answers were used/accepted; invalidate
//! cached answers when their cited facts change.
mod plugin;
mod process;

pub use plugin::ReinforcementPlugin;
pub use process::ReinforcementProcess;
