# phoenix-plugin-tool-bash

Dedicated bash & command execution tool plugin for the Phoenix agent runtime.

## Capabilities
* `process.shell` — Isolated shell command execution.
* `process.execution` — Process spawning, lifecycle, and output capturing.
* `process.terminal` — Terminal session management.

## Usage
```rust
use phoenix_plugin_tool_bash::BashToolPlugin;

let plugin = BashToolPlugin::default();
```
