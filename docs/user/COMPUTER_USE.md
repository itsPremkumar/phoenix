# Computer use: the `computer-use` CLI

Phoenix's computer-use tool is optional and off by default. It wraps the
`computer-use` binary, a cross-platform desktop automation CLI for agents:
screenshots, mouse, keyboard, scroll, displays, accessibility trees, OCR, CDP
browser attach, isolation reporting, and a permission doctor. The same actions
are available as a Rust library, but Phoenix starts with the CLI process
because its newline-delimited JSON protocol is stable and the binary is pinned.

| Item | Value |
|---|---|
| Upstream | [lindoelio/computer-use](https://github.com/lindoelio/computer-use) |
| Version pinned here | `0.3.2` |
| Windows x64 asset | `computer-use-windows-x64.zip`, 1,700,674 bytes |
| SHA-256 | `c41173c6d16a97b6454d5ebc386c98260a14d33789bbabbb7364ddff6386ea11` |
| License | Apache-2.0 OR MIT |

The SHA-256 is the digest published for the release asset: it is the content of
`computer-use-windows-x64.zip.sha256` and the Windows line of `SHA256SUMS` for
`v0.3.2` (checked against the GitHub release on 2026-12-20).

## 1. Install

From the repository root (Windows x64, PowerShell):

```powershell
$computerUse = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\computer\Install-ComputerUse.ps1
```

The script prints **only the installed binary path** on stdout; progress goes
to stderr. Default layout (outside the repository):

```
%LOCALAPPDATA%\phoenix\computer-use\
  0.3.2\
    computer-use.exe       # 4,423,168 bytes
    .installed             # verified archive hash + extracted binary hash
```

Set `PHOENIX_COMPUTER_USE_INSTALL_ROOT` to install somewhere else. The archive
is pinned by version, URL, byte size and SHA-256 in the script; it is
downloaded to a temporary directory and used only after the hash and size
match. A re-run verifies the existing install and prints
`cached computer-use 0.3.2` without downloading anything. The script refuses
non-Windows-x64 hosts with an explicit error instead of a silent no-op.
Binaries are never stored in the repository.

The macOS and Linux builds are distributed on the same upstream release page
(`computer-use-macos-arm64.tar.gz`, `computer-use-linux-x64.tar.gz`); this
installer pins only the Windows x64 asset that Phoenix's PowerShell setup
targets.

## 2. Configure Phoenix (proposed patch)

`phoenix.toml` is operator-owned, so apply this yourself. Computer use stays
disabled until you do. The block below is the architecture default from
`docs/architecture/COMPUTER_USE_ARCHITECTURE.md`; reconcile the exact serde
names with the `phoenix-config` implementation when the plugin lands.

```toml
[tools.computer_use]
enabled = false                # opt in explicitly
backend = "native"             # native | fake (tests only)
allowlist = ["notepad.exe"]     # empty = nothing allowed
foreground_lock = true
require_background = false
model = "ui-tars-1.5-7b"        # resolved through the model catalog
max_screenshot_bytes = 4194304
max_tree_nodes = 4000
max_tree_depth = 12
action_rate_limit = 10
per_action_deadline_ms = 30000
session_idle_timeout_s = 900
```

The limits are the plugin's, not the CLI's: they bound what the agent can
observe and do before anything reaches model context. The binary path is also
typed config (the value printed by the installer); a missing binary is reported
as `not_installed`, never a silent no-op. Nothing in this section is applied by
the installer.

## 3. Platform limits

The tool reports what it cannot do as named states through `doctor` and its
JSON responses; it never pretends an action happened.

| Platform | Limits |
|---|---|
| **Windows 10+** | Run in an interactive desktop session that can send input; Session 0 (a service) has no desktop. The a11y tree is UI Automation; input is UIA control patterns first, with a foreground `activate` fallback under a lock. Per-window capture is one `Windows.Graphics.Capture` frame; when that is unavailable it crops the desktop image and reports `capture_source: "xcap"`, so covered pixels may be wrong. OCR uses `Windows.Media.Ocr` and needs a language pack. Corporate policy can block UIA or simulated input. |
| **Linux X11** | AT-SPI tree, X11 capture, XTest/enigo input. Needs `DISPLAY` and the user that owns the session. Linux OCR is unsupported. |
| **Linux Wayland** | Portal only: ScreenCast for capture and RemoteDesktop for event-tier input, and only when the binary is built with the `portal` feature (the upstream Linux release binary is). Behavior is compositor-dependent; without the portal, Wayland capture and event-tier input are `unsupported`. |
| **macOS 14+** | Requires Screen Recording, Accessibility (also covers Post Event), and Input Monitoring grants. The TCC identity belongs to the signed `Computer Use.app` bundle (`ai.lindoelio.computer-use`); a bare binary has no stable bundle id. `doctor --prompt` requests permissions and `--open-settings` opens the missing pane. |

Other honest limits:

- The binary exposes no TCP server. Phoenix talks to it over stdin/stdout
  (`computer-use serve`, NDJSON) or one action at a time (`exec`).
- The agent-cursor overlay is macOS-only; on other platforms its absence only
  adds a warning.
- Element indices are cached per session: pass the same `--session <ID>` to
  `tree` and to the element action, or the index is stale.
- Screenshots are scaled to a default max width of 1440 px unless
  `--max-width` says otherwise; Phoenix still applies its own byte bound.
- Page content, the clipboard and the a11y tree are untrusted input. They are
  wrapped in boundary markers and never treated as instructions.

## 4. Licenses

Upstream `computer-use` is dual-licensed **Apache-2.0 OR MIT** (Copyright 2026
Lindoélio Lázaro). The `v0.3.2` Windows archive contains only
`computer-use.exe`; the license texts live in the
[upstream repository](https://github.com/lindoelio/computer-use).
Phoenix itself remains under its own repository license. This is an optional
external binary installed outside the repository and is not redistributed with
Phoenix.

## 5. Verify

```powershell
$computerUse = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\computer\Install-ComputerUse.ps1

& $computerUse --version      # computer-use 0.3.2
& $computerUse doctor         # JSON permissions report; exits 0 even when a grant is missing
& $computerUse wait --ms 10    # one JSON action
& $computerUse displays       # connected displays without capturing pixels

Get-FileHash $computerUse -Algorithm SHA256
```

`doctor` is the source of truth for permissions: it prints one JSON object on
stdout (`ok`, `permissions_ok`, `accessibility`, `missing`, `fix`/`fixes`,
`identity`, and platform-specific fields) plus a human-readable summary on
stderr. Phoenix's capability report turns that into `available`,
`not_installed` or `not_configured` and surfaces the platform notes above.
