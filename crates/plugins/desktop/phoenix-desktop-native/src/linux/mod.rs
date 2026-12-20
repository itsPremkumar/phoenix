//! Linux X11 desktop backend.
//!
//! The backend talks to one X server over a single shared connection:
//!
//! - monitors come from `RandR`, with the X screen geometry as a fallback;
//! - capture uses MIT-SHM when the server offers fd-passing segments and the
//!   core `GetImage` request otherwise;
//! - the pointer comes from `QueryPointer` and the active window from
//!   `_NET_ACTIVE_WINDOW`, falling back to `GetInputFocus`;
//! - synthetic input uses XTEST;
//! - input events report a lost listener until an `XRecord`/XI2 listener exists,
//!   because this backend cannot prove input provenance without one;
//! - accessibility elements need AT-SPI, which is not linked into this build.
//!
//! Everything that does not touch a display (keysym tables, keyboard-mapping
//! rows, frame scaling and BMP encoding, capability composition, held-input
//! bookkeeping) lives in the display-independent modules below and is
//! unit-tested on every host.

#[cfg(target_os = "linux")]
mod accessibility;
#[cfg(target_os = "linux")]
mod capture;
#[cfg(target_os = "linux")]
mod connection;
#[cfg(target_os = "linux")]
mod driver;
#[cfg(target_os = "linux")]
mod input;

mod capability;
mod held;
mod keyboard;
mod pixels;
mod util;

#[cfg(target_os = "linux")]
pub(crate) use accessibility::ElementSource;
#[cfg(target_os = "linux")]
pub(crate) use driver::DesktopDriver;
