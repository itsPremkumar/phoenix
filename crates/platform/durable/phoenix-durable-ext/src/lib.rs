//! Built-in coding tools for Phoenix Durable, ported from Pi Durable's
//! `/tools` bundle: `read`, `write`, `edit`, and `bash`. Every tool touches
//! files and processes only through the call's execution environment — without
//! one they fail with a clear error instead of reaching the host.

pub mod coding;

pub use coding::coding_tools_extension;
