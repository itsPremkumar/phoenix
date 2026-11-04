//! Reconciliation: corrections supersede prior facts; competing sources become
//! *uncertainty* rather than being silently overwritten.
mod plugin;
mod process;

pub use plugin::ReconciliationPlugin;
pub use process::ReconciliationProcess;
