//! Social memory — kind `Social`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Social, SocialKind };
pub use plugin::SocialPlugin;
pub use store::SocialStore;
