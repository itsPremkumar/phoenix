# Computer Use Architecture (Rust-native)

Status: proposed architecture
Scope: full desktop computer use for Phoenix agents on Windows, macOS and Linux.

## Intent

Give Phoenix agents the ability to observe and act on a desktop the honest way:
semantic accessibility trees first, screenshots for rendering-only surfaces,
synthetic input only as a bounded fallback, and every permission or platform
limit reported as a typed capability state - never a silent failure.

## Layer diagram

```
Agent loop (phoenix-agent-ai / provider plugin)
  observe -> reason (GUI model) -> act -> verify
        |                |             |
        v                v             v
Tool contract (phoenix-plugin-sdk): computer_observe / computer_act
        |
        v
phoenix-computer-use plugin (feature owner)
  session.rs   one session per agent turn, policy + limits
  policy.rs    app allowlist, foreground lock, password refusal, confirmations
  backend/
    mod.rs     trait DesktopBackend (observe/act/permissions/doctor)
    native.rs  platform composition behind one safe API
    fake.rs    deterministic in-memory desktop for tests
    capture.rs xcap (screen/window PNG, bounded + downscaled)
    input.rs   enigo (mouse/keyboard), background delivery where possible
    a11y.rs    uiautomation (Windows) | atspi (Linux) | accessibility (macOS)
  router.rs    plugin HTTP routes (status, doctor, session control)
  plugin.rs    manifest, permissions, activation
        |
        v
Typed settings (phoenix-config tools.computer_use.*) + catalog entries
```

## Backend contract

```rust
pub trait DesktopBackend: Send + Sync {
    fn permissions(&self) -> Permissions;
    fn list_apps(&self) -> Result<Vec<AppInfo>, ComputerError>;
    fn list_windows(&self, app: &AppSelector) -> Result<Vec<WindowInfo>, ComputerError>;
    fn capture(&self, window: &WindowSelector, options: &CaptureOptions)
        -> Result<AppState, ComputerError>;
    fn act(&self, action: &ComputerAction, policy: &ActionPolicy)
        -> Result<ActionResult, ComputerError>;
}
```
`AppState` carries the element tree, focus/selection, a bounded PNG screenshot
and a compact text rendering. `ComputerAction` is a typed enum (click, type,
key, scroll, drag, set_value, invoke_action) so the model can only request
verbs the policy understands. `NativeBackend` is the production impl; the
`FakeBackend` drives every unit test without a desktop.

Implementation candidates for `NativeBackend`, researched 2026-12-20:
`computer-use` (lindoelio, Apache-2.0/MIT: agent-oriented CLI + library with
a11y tiers, policy/audit, OCR, CDP browser, OpenAI/Anthropic adapters),
`computer-use-rs` (`computer_use`, typed library with a `Backend` trait), or
composing `enigo` + `xcap` + per-OS a11y crates directly.

## Action tiers (most semantic first)

| Tier | Mechanism | Cursor | When |
|---|---|---|---|
| `ax` | UIA / AT-SPI / AX control patterns and values | no | default |
| `event` | posted events to the target process | no | ax pattern missing |
| `activate` | foreground the app (under a lock) then enigo input | yes | legacy apps |
| `synthetic` | private platform focus APIs | maybe | only behind an explicit feature + policy |

Auto mode picks the first tier the policy allows; `--require-background`
refuses every cursor-moving tier.

## Security and honesty rules

- App allowlist and window selectors validated before any action.
- Password/secure fields refuse `set_value` and typing.
- One foreground lock per session; the previous app is restored after.
- Screenshots and trees are bounded (bytes, nodes, depth) and page content is
  untrusted: wrapped in boundary markers, never executed as instructions.
- Nothing from the screen, clipboard or a11y tree is logged at info level.
- Every unavailable capability is a named state: `permission_denied`,
  `unsupported_platform`, `wayland_limited`, `not_installed`.

## Resource limits

`max_screenshot_bytes`, `max_tree_nodes`, `max_tree_depth`, `action_rate_limit`,
`per_action_deadline_ms`, `session_idle_timeout_s` - all typed config with
documented defaults, never hardcoded in Rust.

## Configuration (all soft-coded)

```toml
[tools.computer_use]
enabled = false
backend = "native"            # native | fake (tests only)
allowlist = ["notepad.exe"]    # empty = nothing allowed
foreground_lock = true
require_background = false
model = "ui-tars-1.5-7b"       # resolved through the model catalog
max_screenshot_bytes = 4194304
max_tree_nodes = 4000
max_tree_depth = 12
action_rate_limit = 10
per_action_deadline_ms = 30000
session_idle_timeout_s = 900
```

Binaries, models, limits and allowlists all live here or in the catalog; the
plugin code contains no environment-specific values.

## Agent loop

1. `observe`: tree + bounded screenshot + window identity.
2. `reason`: the configured GUI model returns a typed action (or `done`).
3. `act`: backend executes the action at the best allowed tier.
4. `verify`: re-observe the target and compare (URL/title/focus/value diff).
5. Repeat until `done`, budget exhausted or a policy refusal.

## Platform reality

| Platform | Tree | Capture | Input |
|---|---|---|---|
| Windows 10+ | UIA | PrintWindow/GDI or xcap | UIA patterns, SendInput fallback |
| macOS 14+ | AXUIElement | ScreenCaptureKit (permissions required) | CGEvent to pid |
| Linux X11 | AT-SPI | X11 GetImage | AT-SPI / XTest |
| Linux Wayland | AT-SPI | portal only | portal RemoteDesktop, compositor-dependent |

A platform gap is reported through `permissions()`/doctor, never by pretending
the action happened.

## Testing

- Unit: `FakeBackend` for every action/tier/policy path; pure parsers for
  selectors, key chords, bounds and screenshot scaling.
- Contract: one shared suite run against `FakeBackend` and a gated
  `NativeBackend` (UNRUN when no interactive desktop).
- Policy: allowlist denial, password refusal, foreground lock, rate limit,
  deadline.
- Frontend: capability status states and controls with Testing Library.
- Manual: scripted local-app scenario (open an editor, type, save, reopen)
  recorded in the live-test results.
