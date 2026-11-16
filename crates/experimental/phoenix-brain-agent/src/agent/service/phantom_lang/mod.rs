pub(crate) mod config;
mod detect;

pub use config::{Lang, LangConfig, all_langs};
pub use detect::{detect_lang, detect_language};
