//! Procedural memory — kind `Procedural`, tier `Procedural`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Procedural, ProceduralKind };
pub use plugin::ProceduralPlugin;
pub use store::ProceduralStore;
