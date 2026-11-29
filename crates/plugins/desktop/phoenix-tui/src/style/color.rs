//! Thin compatibility re-export over the canonical color implementation in
//! `phoenix-tui-render::support::color` (this file was byte-identical there;
//! keeping one copy also unifies the color-capability state that used to be
//! split between the two modules). Call sites and the public surface are
//! unchanged; the golden tests live beside the canonical implementation.

pub use phoenix_tui_render::support::color::*;
