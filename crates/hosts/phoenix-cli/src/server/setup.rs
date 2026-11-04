//! Compatibility re-export of the host composition root.
//!
//! The composition root moved to `phoenix-host-composition` (plan §10.3) so the CLI and any
//! other process host assemble plugins through one inspectable library. Every public item
//! the CLI used to own is re-exported unchanged; call sites keep working.

pub use phoenix_host_composition::*;
