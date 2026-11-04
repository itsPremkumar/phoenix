//! Consolidation ("dreaming"): background pass that merges duplicates, promotes
//! reinforced episodic → semantic, expires stale, and emits *proposals* (never writes).
mod plugin;
mod process;

pub use plugin::ConsolidationPlugin;
pub use process::ConsolidationProcess;
