#![forbid(unsafe_code)]
//! Native OS desktop driver plugin for Phoenix.
//!
//! Platform backends implement the [`phoenix_desktop_types::Driver`] and
//! [`phoenix_desktop_types::Accessibility`] contracts. OS calls live here;
//! policy and session state live in `phoenix-desktop-control`.
//!
//! The Windows backend is built on the safe `xcap` capture and `enigo` input
//! wrappers. The Linux backend is built on the safe `x11rb` X11 client: `RandR`
//! for monitors, MIT-SHM (with a `GetImage` fallback) for capture and XTEST for
//! input. Operations that would need a raw OS call beyond those wrappers are
//! deliberately left unimplemented with a typed
//! [`phoenix_desktop_types::DesktopError::Unsupported`] error until Phoenix
//! approves an FFI boundary for them.

mod events;
#[cfg(any(windows, target_os = "linux", test))]
mod frame_geometry;
#[cfg(any(windows, target_os = "linux", test))]
mod held_input;
#[cfg(any(target_os = "linux", test))]
mod linux;
mod platform;
mod plugin;
mod title;
#[cfg(any(not(any(windows, target_os = "linux")), test))]
mod unsupported;
#[cfg(windows)]
mod windows;

pub use plugin::{DesktopNativePlugin, DRIVER_SERVICE, PLUGIN_ID};
