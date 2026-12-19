//! Integration tests for the development-only MCP inspection bridge.
//!
//! The bridge only exists with the `mcp` feature; without it this test crate
//! is empty.

#![cfg(feature = "mcp")]

use egui::Context;
use egui_inspection::InspectionPlugin;
use ui_core::config::UiConfig;
use ui_verify::mcp::{BridgeError, InspectionBridge, tool_names};

#[test]
fn bridge_binds_the_configured_port() -> Result<(), BridgeError> {
    let mut config = UiConfig::defaults()?.verification;
    config.mcp_port = 0; // ephemeral in tests; no hardcoded port
    let context = Context::default();
    let bridge = InspectionBridge::attach(&context, &config)?;
    assert!(bridge.port() > 0);
    bridge.stop()?;
    Ok(())
}

#[test]
fn attach_installs_the_plugin_on_the_callers_context() -> Result<(), BridgeError> {
    let mut config = UiConfig::defaults()?.verification;
    config.mcp_port = 0;
    let context = Context::default();
    let bridge = InspectionBridge::attach(&context, &config)?;
    let installed = context
        .with_plugin::<InspectionPlugin, _>(|_plugin| ())
        .is_some();
    assert!(installed, "the plugin must live on the caller's context");
    bridge.stop()?;
    Ok(())
}

#[test]
fn the_mcp_router_serves_the_inspection_tools() {
    let names = tool_names();
    for expected in [
        "ui_widget_tree",
        "ui_click",
        "ui_type_text",
        "ui_screenshot",
        "ui_wait_for",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "missing {expected} in {names:?}"
        );
    }
}
