# Phoenix

Phoenix is a **local-first, Rust-based AI agent platform** powered by **SurrealDB**.

All local PC features — interactive server & Web UI (`127.0.0.1:8181`), TUI, SurrealDB embedded storage, memory, skills, subagents, automations, local stdio MCP, browser, and voice — work out of the box on your machine.

All cloud-hosting, remote-deployment, background OS service auto-start, LAN/peer discovery, and outbound telemetry features are **off by default**.

## Local PC Quickstart

1. **Copy the example configs** (never commit your local `.env`, `phoenix.toml`, or `llm.yaml`):
   ```powershell
   cp .env.example .env
   cp phoenix.toml.example phoenix.toml
   cp llm.example.yaml llm.yaml
   ```
2. **Add your model key** (or configure a local Ollama/LM Studio endpoint) in `.env` and `llm.yaml`.
3. **Build & run locally**:
   ```powershell
   cargo run -p phoenix-cli --features embedded-db
   ```
   Open `http://127.0.0.1:8181` in your browser (or run `phoenix tui` for the terminal UI).

## Local-First Security & Defaults

- **Loopback only:** `[server].bind = "127.0.0.1"` (`[auth].enabled = false` for single-operator local use).
- **Embedded SurrealDB:** `[database].engine = "surreal"` with local SurrealKV (`path = "phoenix.surrealdb"`).
- **Secrets:** API keys live in `.env` or your OS keychain — never in config files or SurrealDB.
- **Cloud / Hosting / Remote Features (Off by Default):**
  - `[service].enabled = false`, `[service].autostart = false`
  - `[peer_network]` & `mdns_enabled` disabled
  - Remote `ws://` / `wss://` SurrealDB endpoints disabled
  - Container & Linux hosting configs live in [`deploy/`](deploy/) for opt-in use only.
