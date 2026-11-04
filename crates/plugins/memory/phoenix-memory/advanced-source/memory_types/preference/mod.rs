//! Preference memory — kind `Preference`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Preference, PreferenceKind };
pub use plugin::PreferencePlugin;
pub use store::PreferenceStore;
