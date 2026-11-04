//! Note / scratch memory — kind `Note`, tier `Working`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Note, NoteKind };
pub use plugin::NotePlugin;
pub use store::NoteStore;
