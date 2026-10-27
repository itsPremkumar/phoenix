//! Decay: time-based relevance decay and expiration. Expired records are moved to
//! `dormant`/`expired` so they are excluded from default recall but retained.
mod plugin;
mod process;

pub use plugin::DecayPlugin;
pub use process::DecayProcess;
