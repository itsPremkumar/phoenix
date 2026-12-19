# Agent loop: driving the UI over MCP

The Rust frontend can expose its live UI to an external agent through egui's
inspection protocol. The agent reads the AccessKit widget tree, injects real
input events, captures screenshots and waits for the UI to settle, which closes
the loop between "describe the UI" and "verify the UI actually changed".

> **Development only.** The inspection endpoint is unauthenticated: anyone who
> can reach the port can drive the app, read its widget tree and capture its
> screen. It is loopback-only by default and must never be enabled in a shipped
> or release build.

## 1. Run the app with inspection enabled

The desktop app must be built with `eframe`'s `inspection` feature (the
`mcp` feature of `ui-verify` wires the same `egui_inspection` plugin for
verification tooling) and started with the environment variable:

```powershell
$env:EGUI_INSPECTION = "1"   # binds 127.0.0.1:5719
cargo run -p ui-app
```

`EGUI_INSPECTION` accepts:

- unset / empty / `0` / `false` - inspection off (the default, production-safe);
- `1` / `true` - bind `127.0.0.1:5719`;
- any `host:port` - bind that address instead (keep it on loopback).

The port is configured in `rust-frontend/config/ui.toml` as
`[verification] mcp_port`; `ui-verify`'s `InspectionBridge` binds exactly that
value (port `0` asks the OS for an ephemeral port).

## 2. Attach `egui-mcp`

`egui-mcp` is the MCP server that relays tool calls to the inspection endpoint.
Register it with the agent's MCP configuration (stdio transport):

```json
{
  "mcpServers": {
    "egui": { "command": "egui-mcp" }
  }
}
```

Then attach to the running app (host and port default to `127.0.0.1:5719`):

```text
ui_attach { "host": "127.0.0.1", "port": 5719 }
```

## 3. The loop: tree -> act -> screenshot -> wait

1. `ui_widget_tree` - discover widgets, roles, labels and ids. Filter with a
   role or text, and walk into one subtree with `root` when a widget reports
   `omitted_children`. `ui_get_widget` returns one widget's full detail,
   including bounds (logical points).
2. `ui_click` / `ui_type_text` (also `ui_hover`, `ui_scroll`, `ui_drag`,
   `ui_press_key`) - act on a widget by `id`, `role` or text, or on a raw
   position in logical points.
3. `ui_screenshot` - capture the rendered frame as a PNG to check the visual
   result (needs a visible window; a minimized window cannot render).
4. `ui_wait_for` - poll until async or animated UI settles before asserting.

`ui_batch` runs a sequence of those calls in one round trip, for example
`ui_click` followed by `ui_screenshot`.

## 4. Embedding the bridge (`ui-verify` feature `mcp`)

`ui-verify`'s `mcp` module is the app-side half of the same protocol, for
verification tools that need the endpoint without `eframe`:

```rust
let config = ui_core::config::UiConfig::defaults()?;
let bridge = ui_verify::mcp::InspectionBridge::start(&config.verification)?;
let port = bridge.port(); // 0 in => the ephemeral port that was bound
// ... attach egui-mcp to `port`, drive the UI ...
bridge.stop();
```

The `mcp` feature is never enabled by default: without it the module does not
exist, so release builds cannot serve the endpoint by accident.
