# phoenix-plugin-tool-filesystem

Dedicated filesystem tool plugin for the Phoenix agent runtime, following the DeepSeek Harness / Cordis plugin architecture.

## Capabilities
* `workspace.filesystem.read` — Read and inspect files within the workspace path jail.
* `workspace.filesystem.write` — Write and mutate files safely.
* `workspace.filesystem.patch` — Unified diff and block patching.
* `workspace.filesystem.search` — Fast workspace file finding and regex grep.

## Usage
```rust
use phoenix_plugin_tool_filesystem::FilesystemToolPlugin;
use phoenix_plugin_sdk::PluginHost;

let plugin = FilesystemToolPlugin::read_write(vec![".".into()]);
```
