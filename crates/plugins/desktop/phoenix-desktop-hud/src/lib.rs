#![forbid(unsafe_code)]
//! Native desktop HUD overlay plugin for Phoenix.
//!
//! [`render`] converts a [`phoenix_desktop_types::hud::HudScene`] into
//! pixel-space draw commands, [`paint`](mod@paint) paints those commands into
//! a tiny-skia pixmap, [`raster`] paints them into a checked `RGBA8`
//! framebuffer for pixel tests, and [`text`] holds the deterministic
//! placeholder text metrics used until a real font backend is linked.
//!
//! [`surface::HudSurface`] is the native overlay window implementing
//! [`phoenix_desktop_types::Hud`]: a winit 0.30 event loop on a dedicated
//! thread, softbuffer presentation, real keyboard and mouse events mapped by
//! [`input`], and capture hiding. Windows is the supported backend; other
//! platforms return a typed [`phoenix_desktop_types::OverlayError::Unsupported`].
//! [`service::HudService`] is the shared sized plugin-service handle (defined
//! by `phoenix-desktop-types`) a composition registers under
//! `phoenix.desktop.hud`, and [`plugin::DesktopHudPlugin`] is
//! the [`phoenix_plugin_sdk::PhoenixPlugin`] that opens the surface and
//! registers the service for its lifetime. The HUD is a process-wide
//! singleton because winit allows one event loop per process; see the
//! [plugin documentation](plugin).
//!
//! No window, graphics API or operating-system call is made by the pure
//! modules; the native window code is isolated in [`surface`].

pub mod input;
pub mod paint;
pub mod plugin;
pub mod raster;
pub mod render;
pub mod service;
pub mod surface;
pub mod text;

pub use input::{
    click_action, map_key, HudKey, KeyAction, KeyState, ReviewButton, ReviewButtons,
    BUTTON_HEIGHT_PX, DOUBLE_ESCAPE_WINDOW_MS,
};
pub use paint::{paint, Pixmap};
pub use plugin::{
    DesktopHudPlugin, HudPluginError, HudSettings, DEFAULT_HUD_BOUNDS, PLUGIN_ID,
    SURFACE_ALREADY_LIVE,
};
pub use raster::{rasterize, Raster};
pub use render::{
    layout_annotations, layout_context, layout_scene, review_card, DrawCommand, LayoutOptions,
    Point, Rgba,
};
pub use service::{HudService, HUD_SERVICE, HUD_SERVICE_KEY};
pub use surface::{HideReport, HudSurface, UnsupportedHud};
pub use text::{fit, width_px};
