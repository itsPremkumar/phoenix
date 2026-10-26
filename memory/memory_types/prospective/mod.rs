//! Prospective memory — kind `Prospective`, tier `Prospective`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Prospective, ProspectiveKind };
pub use plugin::ProspectivePlugin;
pub use store::ProspectiveStore;
