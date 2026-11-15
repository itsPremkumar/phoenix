# Phoenix

Phoenix is a **local-first, Rust-based AI agent platform** powered by **SurrealDB**.

All local PC features — Web UI (`127.0.0.1:8181`), Terminal UI (`phoenix tui`), embedded SurrealDB storage, memory, skills, subagents, automations, local stdio MCP, browser, and voice — work out of the box on your machine with **zero external database setup**.

All cloud-hosting, remote-deployment, background OS service auto-start, LAN/peer discovery, and outbound telemetry features are **off by default**.

---

## Option 1: One-Click Windows App / Binary Install (Fastest)

Once a `v*` release is published:

- **One-Click Windows Downloader:** Download [`PhoenixDownloader.exe`](https://github.com/itsPremkumar/phoenix/releases/latest/download/PhoenixDownloader.exe) and double-click it — it automatically fetches the latest Phoenix Desktop App (with native tray icon, login auto-start, and embedded SurrealDB) and launches it.
- **Windows (`winget` — after winget-pkgs publish):**
  ```powershell
  winget install itsPremkumar.Phoenix
  ```
- **Windows (PowerShell 1-Liner):**
  ```powershell
  irm https://raw.githubusercontent.com/itsPremkumar/phoenix/main/install.ps1 | iex
  ```
- **macOS / Linux:**
  ```bash
  curl -fsSL https://raw.githubusercontent.com/itsPremkumar/phoenix/main/install.sh | sh
  ```

---

## Option 2: One-Command From-Source Setup (Clone & Run)

Prerequisites: Rust (`cargo`), Node.js 24+, and `pnpm` (or `corepack`).

**Windows (Command Prompt or PowerShell — no execution-policy prompt):**
```powershell
git clone https://github.com/itsPremkumar/phoenix.git
cd phoenix
.\setup.cmd
```

**macOS / Linux:**
```bash
git clone https://github.com/itsPremkumar/phoenix.git
cd phoenix
./setup.sh
```

`setup.ps1` / `setup.sh` automatically:
1. Creates `.env`, `phoenix.toml`, and `llm.yaml` from the example templates (never overwriting existing files).
2. Installs and builds the frontend (`frontend/dist`).
3. Compiles and installs `phoenix` with `--features embedded-db` (SurrealKV embedded — no separate DB install needed).
4. Runs `phoenix doctor` and launches Phoenix at `http://127.0.0.1:8181`.

---

## Free Local Models (Ollama) or API Keys

- **100% Free & Offline (Ollama):** Install [Ollama](https://ollama.com/), pull a model (e.g., `ollama pull llama3.2`), and run:
  ```powershell
  $env:PHOENIX_LLM_PROFILE = "local"
  phoenix
  ```
- **Auto-Detect Existing Setup:** Run `phoenix onboard` to auto-detect local Ollama / LM Studio or API keys (`OPENROUTER_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`) in `.env`.

---

## Local-First Security & Defaults

- **Loopback only:** `[server].bind = "127.0.0.1"` (`[auth].enabled = false` for single-operator local use).
- **Embedded SurrealDB:** `[database].engine = "surreal"` with local SurrealKV (`path = "phoenix.surrealdb"`).
- **Secrets:** API keys live in `.env` or your OS keychain — never in config files or SurrealDB.
- **Cloud / Hosting / Remote Features (Off by Default):**
  - `[service].enabled = false`, `[service].autostart = false`
  - `[peer_network]` & `mdns_enabled` disabled
  - Remote `ws://` / `wss://` SurrealDB endpoints disabled
  - Container & Linux hosting configs live in [`deploy/`](deploy/) for opt-in use only.
