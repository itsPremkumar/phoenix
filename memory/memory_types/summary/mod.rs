//! Summary memory — kind `Summary`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Summary, SummaryKind };
pub use plugin::SummaryPlugin;
pub use store::SummaryStore;
