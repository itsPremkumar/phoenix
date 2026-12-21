# Browser engines: agent-browser and Obscura

Phoenix's browser tool has three optional backends. The default is the existing
Chrome/Edge CDP path; `agent-browser` (a driver) and Obscura (an engine) are
opt-in. This page covers installing the two external binaries, selecting them,
and their limits. Nothing here is required for a fresh install.

## 1. What each tool is

| Tool | Role | Upstream | Version pinned here |
|---|---|---|---|
| **agent-browser** | Agent driver/harness: a native Rust CLI plus a per-session daemon. It exposes accessibility snapshots with `@eN` element refs, 50+ commands, sessions, MCP, and security controls. It drives Chrome, Firefox, Lightpanda or Obscura. | [vercel-labs/agent-browser](https://github.com/vercel-labs/agent-browser) | `0.45.1` |
| **Obscura** | Lightweight headless browser **engine** written in Rust, with native rendering and no Chromium process. Usable standalone (`fetch`, `scrape`, `serve`, `mcp`) or as agent-browser's engine (`--engine obscura`). | [h4ckf0r0day/obscura](https://github.com/h4ckf0r0day/obscura) | `0.2.9` |

They are two layers, not competitors: Obscura is the engine; agent-browser is
the harness an agent can talk to. Obscura can also run on its own.

## 2. Install

From the repository root (Windows x64, PowerShell):

```powershell
$agentBrowser = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\browser\Install-AgentBrowser.ps1
$obscura = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\browser\Install-Obscura.ps1
```

Each script prints **only the installed binary path** on stdout; progress goes
to stderr. Default layout (outside the repository):

```
%LOCALAPPDATA%\phoenix\browser\
  agent-browser\
    agent-browser.exe      # 25,354,752 bytes
    VERSION
    .downloads\            # verified source asset, kept for offline re-install
  obscura\
    0.2.9\
      obscura.exe          # 80,203,776 bytes
      obscura-worker.exe   # 73,622,528 bytes
      vcruntime140.dll
      vcruntime140_1.dll
      .installed
    .downloads\            # verified source archive
```

Set `PHOENIX_BROWSER_INSTALL_ROOT` to install somewhere else. Every asset is
pinned by version, URL, byte size and SHA-256 in the script; a re-run verifies
the existing install and downloads nothing. Binaries are never stored in the
repository.

| Asset | Size | SHA-256 |
|---|---:|---|
| `agent-browser-win32-x64.exe` (v0.45.1) | 25,354,752 B | `a90d64f8b010b0fcba570b4835ccbf8e5b6ca3b0ac9bc325ecb03fa96b19fa29` |
| `obscura-x86_64-windows.zip` (v0.2.9) | 72,908,826 B | `3f0b770e5eee4aa2f3de8c0fff871cab47f5ec3c315312f7659b420acc9554e9` |

The Obscura release also publishes a `SHA256SUMS` asset; the value above is the
digest GitHub reports for the archive. agent-browser has no checksum file, so
its value is likewise the GitHub-published asset digest, recorded in the script.

## 3. Configure Phoenix (proposed patch)

`phoenix.toml` is operator-owned, so apply this yourself. The keys below follow
the plan's `BrowserConfig` surface (`docs/superpowers/plans/2026-12-20-agent-browser-obscura.md`,
Task 1); reconcile the exact serde names with the implementation when it lands.

```toml
[tools]
# Existing browser fields stay as they are.
browser = true

# Backend: chrome_cdp (default) | agent_browser | obscura
browser_backend = "agent_browser"

# Per-call `engine` values the agent may request. Default: ["chrome"].
browser_engine_allowlist = ["chrome", "obscura"]

# Absolute paths printed by the installers; leave unset to look on PATH.
browser_agent_browser_binary = "C:/Users/<you>/AppData/Local/phoenix/browser/agent-browser/agent-browser.exe"
browser_obscura_binary = "C:/Users/<you>/AppData/Local/phoenix/browser/obscura/0.2.9/obscura.exe"

# Bounds for the daemon and for accessibility snapshots.
browser_idle_timeout_s = 300
browser_snapshot_max_depth = 12
browser_snapshot_max_nodes = 2000
```

A backend is disabled unless its binary is configured or detected. The
capability report shows each one as `available`, `not_installed` or
`not_configured` with the reason; a missing backend is reported honestly and
never falls back silently to another engine.

## 4. Engine selection

- **Phoenix side:** the backend default is `chrome_cdp`; the optional per-call
  `engine` argument must be in `browser_engine_allowlist` or the call is refused.
  The existing host allowlist and URL checks apply to every backend and are
  never widened by one.
- **agent-browser side:** `--engine <name>` (or `AGENT_BROWSER_ENGINE`), with
  `chrome` (default), `lightpanda`, `obscura` and `firefox`. Point it at the
  Obscura binary explicitly:

  ```powershell
  & $agentBrowser --engine obscura --executable-path $obscura open https://example.com
  ```

  `--executable-path` also has the `AGENT_BROWSER_EXECUTABLE_PATH` environment
  variable. `AGENT_BROWSER_OBSCURA_STEALTH=1` requests Obscura's stealth mode.
- **Obscura standalone:**

  ```powershell
  & $obscura fetch --dump text https://example.com
  & $obscura serve --port 9222          # CDP endpoint for other clients
  & $obscura scrape --help             # batch/DOM extraction
  & $obscura mcp                      # MCP server
  ```

## 5. Limits

- **Obscura is not Chrome.** Its project benchmark reports 83.3% of Core Web
  Platform Test subtests (86.8% Relevant, 67.6% Full). These are
  project-published, no-render-profile figures; they do not prove that every
  Chrome API, CDP command or site works. agent-browser's own help warns of
  accessibility, iframe and screenshot fidelity gaps with Obscura.
- **Private addresses are blocked by default.** Obscura refuses loopback,
  RFC1918 and link-local URLs (SSRF protection). For local development set
  `OBSCURA_ALLOW_PRIVATE_NETWORK=1` or pass `--allow-private-network`.
- **Some agent-browser flags are rejected with Obscura**, including
  `--proxy-bypass` (and `AGENT_BROWSER_PROXY_BYPASS` / `NO_PROXY`), `--webgpu`,
  `--ca-cert`, `--args`, profiles, state and extensions. Clear `NO_PROXY` before
  launching if it is set in your shell.
- **Snapshots are bounded.** agent-browser's accessibility snapshot scales
  poorly on huge trees, so Phoenix applies `snapshot_max_depth` /
  `snapshot_max_nodes`, bounded stdout and a per-command deadline. The daemon
  has an idle timeout and is closed with the session; no orphan daemons.
- **Page content is untrusted.** Snapshots are wrapped in boundary markers and
  are never instructions. The auth vault is opt-in and its secrets never enter
  tool output.
- **Performance claims are project-published.** Obscura is much faster and
  lighter than headless Chrome on simple pages and slower on heavy SPAs; this
  checkout has not independently benchmarked that (see the browser section of
  `PHOENIX_PERFORMANCE_BASELINE.md`). WebGL is an opt-in Linux x86-64 preview.
- **Platform:** the installers pin Windows x64 assets only; other platforms get
  an honest error instead of a silent no-op.

## 6. Licenses

Both projects and their released binaries are Apache-2.0. Phoenix itself
remains under its own repository license; these are optional external binaries
installed outside the repository and are not redistributed with Phoenix.

## 7. Verify

```powershell
$agentBrowser = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\browser\Install-AgentBrowser.ps1
$obscura = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\browser\Install-Obscura.ps1

& $agentBrowser --version   # agent-browser 0.45.1
& $obscura --version        # obscura 0.2.9
& $agentBrowser doctor      # diagnose install issues

Get-FileHash `
  "$env:LOCALAPPDATA\phoenix\browser\agent-browser\.downloads\agent-browser-win32-x64.exe", `
  "$env:LOCALAPPDATA\phoenix\browser\obscura\.downloads\obscura-x86_64-windows.zip" `
  -Algorithm SHA256
```

The installer already refuses any file whose hash or size differs from the
values in section 2. A functional check with both binaries (local page, open,
snapshot, click, URL change) is recorded in the browser section of
`PHOENIX_PERFORMANCE_BASELINE.md`.
