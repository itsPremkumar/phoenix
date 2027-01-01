//! Held key and button tracking for the Linux X11 input path.
//!
//! The implementation is OS-neutral and shared with the Windows input path;
//! it lives in `crate::held_input`.

#[cfg(target_os = "linux")]
pub(crate) use crate::held_input::{HeldInputs, PrimitiveSink};
