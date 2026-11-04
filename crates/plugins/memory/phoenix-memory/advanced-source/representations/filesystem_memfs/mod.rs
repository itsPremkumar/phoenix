//! File / MemFS representation (Memory-as-files with hierarchy + git history.).
mod encoder;
mod plugin;

pub use encoder::{ FilesystemMemfsEncoder, FilesystemMemfsEncoderTrait };
pub use plugin::FilesystemMemfsPlugin;
