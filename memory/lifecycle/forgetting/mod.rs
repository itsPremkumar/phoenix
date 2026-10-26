//! Forgetting: soft (dormant/expired, retained) vs hard purge (delete every derived
//! vector, cache, edge and trace). Explicit user erasure is always a hard purge.
mod plugin;
mod process;

pub use plugin::ForgettingPlugin;
pub use process::ForgettingProcess;
