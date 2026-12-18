# Phoenix Rust Frontend (egui) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a complete, production-grade egui frontend for Phoenix in a new root-level `rust-frontend/` workspace, using the existing `frontend/` React app strictly as a read-only reference, with every value soft-coded in configuration and an agent-first verification harness.

**Architecture:** A self-contained Cargo workspace at `rust-frontend/` (its own `[workspace]`, so the root workspace is untouched) split into focused crates: `ui-core` (config, copy, state, routing), `ui-design` (theme tokens and accessible primitives), `ui-api` (HTTP/SSE client and typed models), `ui-sections` (feature screens), `ui-verify` (headless harness, diagnostics, read-only guard) and `ui-app` (the eframe binary, tray and sidecar lifecycle). No view hardcodes a color, size, string, route, endpoint, timeout, limit or feature list: all of them resolve from `rust-frontend/config/*.toml` at startup.

**Dependency direction (no cycles):** `ui-design` <- `ui-core` <- `ui-api` <- `ui-sections` <- `ui-verify` / `ui-app`. `ui-design` never imports `ui-core`: primitives take resolved labels as `&str`, never `CopyCatalog`. `ui-core` may import `ui-design` (`ScreenContext` holds `TokenSet`) but never `ui-api`.

**Tech Stack:** Rust 1.99.1 (same as the repository pin), `egui`/`eframe` 0.38, `egui_extras` 0.38, `egui_kittest` 0.38 for headless tests, `egui_inspection` + `egui_mcp` 0.4 for live agent control (dev-only feature), `wgpu`, `reqwest` + `tokio` for the Phoenix gateway API, `serde` + `toml` for configuration, `tray-icon` + `muda` (desktop integration), `tracing` + `tracing-appender`.

**Spec:** `PHOENIX_RUST_FRONTEND_FRAMEWORK_EVALUATION.md` (framework decision), `PHOENIX_EGUI_ECOSYSTEM_RESEARCH.md` (egui crate survey), `PHOENIX_AGENTIC_UI_VERIFICATION_PLAYBOOK.md` (verification requirements), and the read-only reference app in `frontend/` (React 19 + Tauri).

## Global Constraints

- The existing `frontend/` tree is **read-only reference**. Never edit, move, delete or regenerate anything under it, not even temporarily. The read-only guard compares `git status --porcelain -- frontend` against the kickoff baseline recorded in `.superpowers/sdd/frontend-baseline.txt` (`readonly.baseline_file`); only porcelain entries absent from that baseline fail. This is the same acceptance sentence every subsystem plan uses.
- **Path base:** every configured path is repository-root relative. The app resolves the repository root once with `git rev-parse --show-toplevel` (fallback: the optional `paths.repo_root` setting), and `paths.copy_file` names the copy catalog. Tests reach shipped files through `env!("CARGO_MANIFEST_DIR")` helpers, never `../` guesses.
- **Shared file ownership:** `config/ui.toml`, `config/copy.toml`, `config/themes/*.toml`, `ui-core/src/{config,state,read,lib}.rs`, `ui-api/src/{models,lib}.rs` and `ui-sections/src/lib.rs` are owned by this foundation plan. Subsystem plans extend them only through their own module files plus one registration line; the integration owner (the controller) serializes edits.
- **Soft coding only:** no environment-specific value, color, size, radius, font, motion constant, user-visible string, route, section list, endpoint, port, timeout, retry count, limit, diagnostic code, feature toggle or policy path may appear as a literal in view or app code. Each resolves from `rust-frontend/config/*.toml`. Structural literals (Rust type and enum names, TOML keys, protocol constants like `GET`, fixture file names, test expectations) are allowed and documented where non-obvious.
- Rust toolchain **1.99.1** via `rust-frontend/rust-toolchain.toml`.
- Per repository policy: no `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result<(), E>` and use `?`.
- No embedded database, no SurrealDB storage features, no `mem://` endpoints. `rust-frontend` talks to the existing Phoenix gateway over HTTP only.
- All Cargo commands run with a short space-free `CARGO_TARGET_DIR` (`C:\phx-t` on this host) and `-j 1`.
- Commit steps run only when the operator authorized commits for the task; otherwise stop after the verification step.
- Every new file gets one clear responsibility. Views stay small; heavy logic lives in testable non-UI modules.

## Review Focus

1. **Partial streaming markdown** - an LLM reply mid-stream contains unclosed code fences, tables and links; rendering must never panic, must heal partial syntax and must keep the last good layout.
2. **Very long transcripts** - a thread with 10k+ messages must stay bounded in frame time and memory through virtualization and caches.
3. **Misconfiguration** - a bad endpoint file, missing theme token, unknown navigation id or unreadable copy key must produce one actionable typed error, never a silent default or a panic.
4. **Stream disconnect/reconnect** - an SSE drop mid-answer must not duplicate or lose messages, and the UI must show honest connection state.
5. **DPI and theme changes at runtime** - scale changes (1x/1.5x/2x) and light/dark switches must not clip text or leave stale colors; snapshots exist per scale and theme.

## File Structure

```
rust-frontend/
├── Cargo.toml                     # isolated [workspace], lints, shared deps
├── rust-toolchain.toml             # 1.99.1
├── rustfmt.toml
├── clippy.toml
├── config/
│   ├── ui.toml                    # paths, api, navigation ids/icons, limits, verification, readonly policy
│   ├── copy.toml                  # every user-visible string
│   └── themes/
│       ├── phoenix-dark.toml
│       └── phoenix-light.toml
├── scripts/
│   └── verify.ps1                 # AGENTS.md gate list + readonly guard + hardcode audit
├── crates/
│   ├── ui-core/                   # config, copy, app state, routing types
│   ├── ui-design/                 # tokens, theme, primitives
│   ├── ui-api/                    # HTTP client, SSE decoder, typed models
│   ├── ui-sections/               # chat, bots, projects, kanban, ... screens
│   ├── ui-verify/                 # harness, diagnostics, guard, hardcode audit CLI
│   └── ui-app/                    # eframe binary, tray, autostart, sidecar
└── tests/
    ├── fixtures/
    │   ├── chat/                  # foundation-shipped SSE and history fixtures (consumed, never redefined)
    │   └── screens/               # known-bad UI fixtures for diagnostics
    └── snapshots/                 # golden PNGs, generated per theme/scale
```

## Soft-Coding Policy (enforced)

| Category | Owner file | Example |
|---|---|---|
| Deployment settings | `config/ui.toml` | API endpoints file, timeouts, retries, MCP port |
| Design values | `config/themes/*.toml` | colors, spacing, radius, type scale, motion |
| User-visible text | `config/copy.toml` | button labels, empty states, errors |
| Navigation and composition | `config/ui.toml` | ordered section ids, feature toggles |
| Runtime limits | `config/ui.toml` | visible message cap, cache entries |
| Verification policy | `config/ui.toml` | diagnostic codes, hardcode patterns, snapshot dir |
| Read-only policy | `config/ui.toml` | guarded paths (`frontend/`) |

`ui-verify`'s `hardcode-audit` binary scans the configured paths for the configured regex patterns and fails with file:line on any match. New literals that legitimately belong in code must be added to the audit's allowlist with a comment explaining why, or better, moved into config.

---

### Task 1: Isolated workspace + typed configuration loader

**Files:**
- Create: `rust-frontend/Cargo.toml`
- Create: `rust-frontend/rust-toolchain.toml`
- Create: `rust-frontend/rustfmt.toml`
- Create: `rust-frontend/clippy.toml`
- Create: `rust-frontend/config/ui.toml`
- Create: `rust-frontend/crates/ui-core/Cargo.toml`
- Create: `rust-frontend/crates/ui-core/src/lib.rs`
- Create: `rust-frontend/crates/ui-core/src/config.rs`
- Create: `rust-frontend/crates/ui-core/src/paths.rs`
- Create: `rust-frontend/crates/ui-core/tests/config.rs`
- Create: `rust-frontend/crates/ui-design/Cargo.toml`, `src/lib.rs`
- Create: `rust-frontend/crates/ui-api/Cargo.toml`, `src/lib.rs`
- Create: `rust-frontend/crates/ui-sections/Cargo.toml`, `src/lib.rs`
- Create: `rust-frontend/crates/ui-verify/Cargo.toml`, `src/lib.rs`
- Create: `rust-frontend/crates/ui-app/Cargo.toml`, `src/main.rs`

**Interfaces:**
- Consumes: nothing.
- Produces:
  - `ui_core::config::{UiConfig, WindowConfig, PathsConfig, ApiSettings, ThemeSettings, NavigationConfig, NavigationEntry, LimitsConfig, VerificationConfig, ReadonlyConfig}` with `ReadonlyConfig { paths: Vec<String>, baseline_file: PathBuf }`
  - `ui_core::paths::resolve_repo_root(paths: &PathsConfig) -> Result<PathBuf, ConfigError>`
  - `UiConfig::defaults() -> Result<UiConfig, ConfigError>`
  - `UiConfig::from_toml(source: &str) -> Result<UiConfig, ConfigError>`
  - `UiConfig::load(path: &Path) -> Result<UiConfig, ConfigError>`
  - `UiConfig::validate(&self, repo_root: &Path) -> Result<(), ConfigError>`
  - `ConfigError::{Read { path, source }, Parse { path, source }, Validation { field, message }}`

- [ ] **Step 1: Create the isolated workspace skeleton**

`rust-frontend/Cargo.toml`:

```toml
[workspace]
resolver = "3"
members = ["crates/ui-core", "crates/ui-design", "crates/ui-api", "crates/ui-sections", "crates/ui-verify", "crates/ui-app"]

[workspace.package]
edition = "2024"
rust-version = "1.99"
license = "MIT OR Apache-2.0"
publish = false

[workspace.dependencies]
serde = { version = "1", features = ["derive"] }
toml = "1"
egui = "0.38"
eframe = "0.38"
egui_extras = "0.38"
egui_kittest = "0.38"

[workspace.lints.rust]
unsafe_code = "forbid"
unsafe_op_in_unsafe_fn = "deny"
unused = { level = "deny", priority = -1 }
noop_method_call = "deny"
non_ascii_idents = "deny"
ffi_unwind_calls = "deny"
future_incompatible = "deny"
let_underscore_drop = "deny"
unused_qualifications = "warn"
unreachable_pub = "warn"
missing_debug_implementations = "warn"
macro_use_extern_crate = "warn"
meta_variable_misuse = "warn"
missing_abi = "warn"
rust_2018_idioms = "warn"
explicit_outlives_requirements = "warn"
trivial_casts = "warn"
trivial_numeric_casts = "warn"
unused_lifetimes = "warn"
unused_macro_rules = "warn"
variant_size_differences = "warn"

[workspace.lints.clippy]
pedantic = { level = "warn", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
dbg_macro = "deny"
mem_forget = "deny"
undocumented_unsafe_blocks = "deny"
multiple_unsafe_ops_per_block = "deny"
suspicious_operation_groupings = "deny"
lossy_float_literal = "deny"
as_conversions = "warn"
cast_possible_truncation = "warn"
cast_precision_loss = "warn"
cast_sign_loss = "warn"
wildcard_imports = "warn"
else_if_without_else = "warn"
cognitive_complexity = "warn"
too_many_arguments = "warn"
too_many_lines = "warn"
indexing_slicing = "warn"
integer_division = "warn"
exit = "warn"
print_stdout = "warn"
print_stderr = "warn"
```

`rust-frontend/rust-toolchain.toml`:

```toml
[toolchain]
channel = "1.99.1"
components = ["clippy", "rustfmt"]
```

Each crate's `Cargo.toml` uses `[lints] workspace = true`. `rust-frontend/clippy.toml` starts empty except documented thresholds added only when a lint needs them.

`rust-frontend/config/ui.toml` (values are data; every one is consumed by code):

```toml
[window]
width = 1400
height = 900
min_width = 960
min_height = 600
resizable = true
decorations = true

[paths]
# Optional fallback used only when `git rev-parse --show-toplevel` is unavailable.
# repo_root = "."
copy_file = "rust-frontend/config/copy.toml"

[api]
endpoints_file = "config/endpoints.json"
request_timeout_ms = 30000
stream_timeout_ms = 300000
retry_attempts = 3
retry_backoff_ms = 500
user_agent = "phoenix-rust-frontend"

[theme]
default = "phoenix-dark"
directory = "rust-frontend/config/themes"

[navigation]
entries = [
  { id = "chat", icon = "chat" },
  { id = "messages", icon = "message" },
  { id = "runs", icon = "run" },
  { id = "bots", icon = "bot" },
  { id = "projects", icon = "folder" },
  { id = "kanban", icon = "columns" },
  { id = "workflows", icon = "workflow" },
  { id = "forge", icon = "hammer" },
  { id = "workforce", icon = "users" },
  { id = "memory", icon = "memory" },
  { id = "settings", icon = "settings" },
  { id = "apex", icon = "apex" },
  { id = "completion", icon = "completion" },
  { id = "proactive", icon = "proactive" },
  { id = "design-system", icon = "palette" },
]

[limits]
max_visible_messages = 200
markdown_cache_entries = 2000
toast_capacity = 5
transcript_search_results = 100

[verification]
snapshot_dir = "rust-frontend/tests/snapshots"
snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"
script_dir = "rust-frontend/tests/scripts" # single name for script/story inputs; no `story_dir` alias
fixture_dir = "rust-frontend/tests/fixtures"
diagnostic_codes = ["overlap", "clipped_text", "zero_size", "duplicate_id", "unnamed_control", "contrast", "off_screen"]
mcp_port = 5719
snapshot_threshold = 0.6
snapshot_max_failed_pixels = 0
contrast_ratio_min = 4.5

[verification.hardcode]
paths = ["rust-frontend/crates/ui-sections/src", "rust-frontend/crates/ui-app/src"]
patterns = ["Color32::from_rgb", "Color32::from_rgba", "#[0-9a-fA-F]{6}", "127\\.0\\.0\\.1:[0-9]+", "http://localhost"]
allow = []

[readonly]
paths = ["frontend"]
baseline_file = ".superpowers/sdd/frontend-baseline.txt"
```

- [ ] **Step 2: Write the failing config tests**

`rust-frontend/crates/ui-core/tests/config.rs`:

```rust
use std::path::Path;

use ui_core::config::{ConfigError, UiConfig};

#[test]
fn embedded_config_loads_with_expected_shape() -> Result<(), ConfigError> {
    let config = UiConfig::defaults()?;
    assert!(config.window.width > 0);
    assert!(!config.navigation.entries.is_empty());
    assert!(config.api.request_timeout_ms > 0);
    Ok(())
}

#[test]
fn unknown_field_is_rejected_with_its_name() {
    let source = "[window]\nwidth = 1\nheight = 1\nmin_width = 1\nmin_height = 1\nresizable = true\ndecorations = true\nmystery = 1\n";
    let error = UiConfig::from_toml(source);
    assert!(matches!(error, Err(ConfigError::Parse { .. })));
}

#[test]
fn missing_file_reports_the_path() {
    let error = UiConfig::load(Path::new("does/not/exist.toml"));
    assert!(matches!(&error, Err(ConfigError::Read { path, .. }) if path.as_path() == Path::new("does/not/exist.toml")));
}

#[test]
fn zero_timeout_is_a_validation_error() -> Result<(), ConfigError> {
    let mut config = UiConfig::defaults()?;
    config.api.request_timeout_ms = 0;
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let error = config.validate(&repo_root);
    assert!(matches!(&error, Err(ConfigError::Validation { field, .. }) if field.as_str() == "api.request_timeout_ms"));
    Ok(())
}
```

Note: tests never use `panic!` (the workspace denies Clippy's `panic` lint on all targets); failure assertions use `assert!`/`matches!` and tests return `Result`.

- [ ] **Step 3: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-core --test config`
Expected: compile error - `ui_core::config` does not exist yet.

- [ ] **Step 4: Implement the config types in `crates/ui-core/src/config.rs`**

All structs derive `Debug, Clone, PartialEq`, use `Deserialize` with `#[serde(deny_unknown_fields)]`, and no field is `Option` unless the TOML truly makes it optional (`PathsConfig::repo_root` is the only optional path). `UiConfig::defaults()` parses `include_str!("../../../config/ui.toml")`. `load` reads the file and maps I/O errors into `ConfigError::Read`. `resolve_repo_root` returns `paths.repo_root` when set (validated to exist), otherwise runs `git rev-parse --show-toplevel` once and maps failure to `ConfigError::Validation { field: "paths.repo_root" }`. `validate(repo_root)` resolves every configured path against the repository root (`paths.copy_file`, `theme.directory`, `api.endpoints_file`, `verification.*`, `readonly.paths`, `readonly.baseline_file`) and checks: positive timeouts and retry backoff, non-empty navigation ids with unique ids, existing theme directory and default theme file, existing endpoints file, non-empty readonly paths, `mcp_port > 0`, `max_visible_messages > 0`, `contrast_ratio_min > 0`. Scalar checks run before navigation and path existence, so one bad value yields one exact dotted field. Every failure names that field.

`crates/ui-core/src/lib.rs` exports `pub mod config;` and `pub mod paths;`.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-core --test config`
Expected: `4 passed`.

- [ ] **Step 6: Run the workspace gates**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo fmt --all --check`
Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo clippy --workspace --all-targets -- -D warnings`
Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo check --workspace --all-targets`
Expected: exit code 0 for each.

- [ ] **Step 7: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): scaffold egui workspace with typed config"
```

---

### Task 2: Copy catalog and theme tokens

**Files:**
- Create: `rust-frontend/config/copy.toml`
- Create: `rust-frontend/config/themes/phoenix-dark.toml`
- Create: `rust-frontend/config/themes/phoenix-light.toml`
- Create: `rust-frontend/crates/ui-core/src/copy.rs`
- Create: `rust-frontend/crates/ui-core/tests/copy.rs`
- Create: `rust-frontend/crates/ui-design/src/tokens.rs`
- Create: `rust-frontend/crates/ui-design/src/theme.rs`
- Create: `rust-frontend/crates/ui-design/tests/tokens.rs`
- Modify: `rust-frontend/crates/ui-core/src/lib.rs`
- Modify: `rust-frontend/crates/ui-design/src/lib.rs`

**Interfaces:**
- Consumes: `UiConfig::defaults`, `ThemeSettings { default, directory }` from Task 1.
- Produces:
  - `ui_core::copy::{CopyCatalog, CopyError}` with `CopyCatalog::load(path: &Path) -> Result<Self, CopyError>`, `get(&self, key: &str) -> Result<&str, CopyError>` and `iter(&self) -> impl Iterator<Item = (&str, &str)>`
  - `ui_design::tokens::{TokenSet, ColorTokens, SpacingScale, RadiusScale, TypeScale, TextStyle, MotionTokens, TokenError}`
  - `TokenSet::from_toml(source: &str) -> Result<Self, TokenError>`
  - `TokenSet::load(path: &Path) -> Result<Self, TokenError>`
  - `TokenSet::validate(&self) -> Result<(), TokenError>`
  - `ui_design::theme::{Theme, ThemeLoader}` with `ThemeLoader::new(directory: &Path) -> Self` and `load(&self, name: &str) -> Result<Theme, TokenError>`

- [ ] **Step 1: Write the failing tests**

`crates/ui-core/tests/copy.rs`:

```rust
use ui_core::copy::{CopyCatalog, CopyError};

fn copy_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/copy.toml")
}

#[test]
fn shipped_catalog_has_no_empty_values() -> Result<(), CopyError> {
    let catalog = CopyCatalog::load(&copy_path())?;
    assert!(catalog.iter().all(|(_, value)| !value.trim().is_empty()));
    Ok(())
}

#[test]
fn missing_key_is_reported_with_the_key() -> Result<(), CopyError> {
    let catalog = CopyCatalog::load(&copy_path())?;
    match catalog.get("chat.does_not_exist") {
        Err(CopyError::Missing { key }) => assert_eq!(key, "chat.does_not_exist"),
        other => assert!(other.is_err()),
    }
    Ok(())
}
```

`crates/ui-design/tests/tokens.rs`:

```rust
use ui_design::tokens::TokenSet;

#[test]
fn shipped_dark_theme_parses() -> Result<(), ui_design::tokens::TokenError> {
    let source = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/themes/phoenix-dark.toml"));
    let tokens = TokenSet::from_toml(source)?;
    assert!(tokens.validate().is_ok());
    Ok(())
}

#[test]
fn missing_color_names_the_field() {
    let source = "[color]\nsurface = \"#000000\"\n";
    let error = TokenSet::from_toml(source);
    assert!(matches!(error, Err(ui_design::tokens::TokenError::Missing { ref path }) if path.starts_with("color.")));
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-core --test copy; cargo test -p ui-design --test tokens`
Expected: compile errors - `copy` and `tokens` modules do not exist.

- [ ] **Step 3: Create the data files**

`config/copy.toml` starts with the real labels referenced by the shell and chat: `app.title` (the window title), `nav.chat`, `nav.messages`, `nav.runs`, `nav.bots`, `nav.projects`, `nav.kanban`, `nav.workflows`, `nav.forge`, `nav.workforce`, `nav.memory`, `nav.settings`, `nav.apex`, `nav.completion`, `nav.proactive`, `nav.design-system`, `chat.send`, `chat.stop`, `chat.empty`, `chat.placeholder`, `state.loading`, `state.offline`, `error.config`. A test asserts `nav.<id>` exists for every `[navigation]` id and that there is no orphan `nav.*` key. Values come from reading the old frontend's strings (read-only reference) without copying code.

`config/themes/phoenix-dark.toml` (light mirrors it):

```toml
name = "phoenix-dark"

[color]
surface = "#0b0d12"
surface_raised = "#141821"
surface_overlay = "#1b2130"
text_primary = "#f2f4f8"
text_muted = "#8b93a7"
text_disabled = "#5b6274"
accent = "#356df3"
accent_text = "#ffffff"
danger = "#e5484d"
success = "#30a46c"
warning = "#f5a524"
border = "#232a36"
focus_ring = "#7aa2ff"

[spacing]
xs = 4.0
sm = 8.0
md = 12.0
lg = 16.0
xl = 24.0

[radius]
sm = 4.0
md = 8.0
lg = 12.0

[typography.body]
family = "Inter"
size = 14.0
line_height = 20.0
weight = 400

[typography.title]
family = "Inter"
size = 20.0
line_height = 28.0
weight = 600

[motion]
fast_ms = 120
normal_ms = 220
spring_duration_ms = 260
spring_bounce = 0.1
```

Seed the color values by converting the HSL custom properties in `frontend/src/styles/globals.css` (`:root` for light, `.dark` for dark) to sRGB hex. Do not edit that file.

- [ ] **Step 4: Implement `copy.rs` and `tokens.rs`**

`CopyCatalog` flattens nested TOML tables into dotted keys at load time. `CopyError::{Read, Parse, Missing { key }}` carry context. `TokenSet` uses required (non-`Option`) fields so a missing token fails during deserialization with the dotted path; `validate` rejects non-finite or negative spacing/radius/size values and empty font families. `ThemeLoader` joins `directory + name + ".toml"` and maps I/O errors into `TokenError::Read { path, source }`.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-core --test copy; cargo test -p ui-design --test tokens`
Expected: `2 passed` and `2 passed`.

- [ ] **Step 6: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add copy catalog and theme token loaders"
```

---

### Task 2b: First runnable window (smoke milestone)

**Files:**
- Modify: `rust-frontend/crates/ui-app/src/main.rs`
- Create: `rust-frontend/crates/ui-app/src/window.rs`
- Create: `rust-frontend/crates/ui-app/tests/window_config.rs`

**Interfaces:**
- Consumes: `UiConfig` from Task 1, `CopyCatalog` from Task 2.
- Produces: `ui_app::window::WindowOptions` with `WindowOptions::from_config(config: &UiConfig, copy: &CopyCatalog) -> eframe::NativeOptions`, and a runnable `cargo run -p ui-app` window.

- [ ] **Step 1: Write the failing test**

```rust
use ui_app::window::WindowOptions;
use ui_core::config::UiConfig;
use ui_core::copy::CopyCatalog;

#[test]
fn window_options_follow_config() -> Result<(), Box<dyn std::error::Error>> {
    let config = UiConfig::defaults()?;
    let copy = CopyCatalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/copy.toml"))?;
    let options = WindowOptions::from_config(&config, &copy);
    let size = options.viewport.inner_size;
    assert_eq!(size.map(|size| (size.x, size.y)), Some((config.window.width, config.window.height)));
    assert_eq!(options.viewport.title.as_deref(), Some(copy.get("app.title")?));
    Ok(())
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-app --test window_config`
Expected: compile error - `ui_app::window` does not exist.

- [ ] **Step 3: Implement the window options and a minimal app**

`WindowOptions::from_config` maps `window.width`, `window.height`, `window.min_width`, `window.min_height`, `window.resizable` and `window.decorations` into `eframe::NativeOptions`, and resolves the title from `copy.get("app.title")`. `main` loads `UiConfig::defaults()`, resolves the repository root with `resolve_repo_root`, loads the copy catalog from `paths.copy_file`, builds the options and calls `eframe::run_native` with an `App` that paints one centered label from `copy.get("app.title")`. Check the exact eframe 0.38 `ViewportBuilder` API before writing it. No literal sizes or titles.

- [ ] **Step 4: Run the test to verify it passes**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-app --test window_config`
Expected: `1 passed`.

- [ ] **Step 5: Open the window manually**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo run -p ui-app`
Expected: a native Phoenix window opens at the configured size with the title from `app.title`. Close it to exit.

- [ ] **Step 6: Report (no commit unless authorized)**

---

### Task 3: Accessible design primitives with semantic and snapshot tests

**Files:**
- Create: `rust-frontend/crates/ui-design/src/primitives/mod.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/button.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/badge.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/status_dot.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/tabs.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/toolbar.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/search_field.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/modal.rs`
- Create: `rust-frontend/crates/ui-design/src/primitives/toast.rs`
- Create: `rust-frontend/crates/ui-design/tests/primitives.rs`
- Modify: `rust-frontend/crates/ui-design/src/lib.rs`

**Interfaces:**
- Consumes: `TokenSet` from Task 2. Never `CopyCatalog`: `ui-design` does not depend on `ui-core`, so primitives take resolved labels as `&str`.
- Produces (each registers an AccessKit role and label):
  - `ui_design::primitives::{ButtonKind, Tone, Status, TabItem, Toast, ModalResponse}`:
    - `ButtonKind::{Primary, Secondary, Ghost, Danger}`
    - `Tone::{Neutral, Accent, Success, Warning, Danger}`
    - `Status::{Idle, Busy, Online, Offline, Warning, Error}`
    - `TabItem { id: String, label: String, enabled: bool }`
    - `Toast { id: u64, tone: Tone, message: String }`
    - `ModalResponse::{Open, Dismissed, Submitted}`
  - `button(ui: &mut Ui, tokens: &TokenSet, label: &str, kind: ButtonKind, enabled: bool) -> Response`
  - `badge(ui: &mut Ui, tokens: &TokenSet, label: &str, tone: Tone) -> Response`
  - `status_dot(ui: &mut Ui, tokens: &TokenSet, status: Status) -> Response`
  - `tabs(ui: &mut Ui, tokens: &TokenSet, items: &[TabItem], selected: &mut usize) -> Response`
  - `toolbar(ui: &mut Ui, tokens: &TokenSet, content: impl FnOnce(&mut Ui)) -> Response`
  - `search_field(ui: &mut Ui, tokens: &TokenSet, text: &mut String, hint: &str) -> Response`
  - `modal(ui: &mut Ui, tokens: &TokenSet, title: &str, content: impl FnOnce(&mut Ui)) -> ModalResponse`
  - `toast(ui: &mut Ui, tokens: &TokenSet, toast: &Toast) -> Response`

- [ ] **Step 1: Write the failing tests**

`tests/primitives.rs` uses `egui_kittest::{Harness, kittest::{Queryable, NodeT}}`:

```rust
#[test]
fn button_exposes_role_and_label_and_click() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = TokenSet::from_toml(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/themes/phoenix-dark.toml")))?;
    let mut clicked = false;
    let mut harness = Harness::new_ui(|ui| {
        let response = button(ui, &tokens, "Send", ButtonKind::Primary, true);
        if response.clicked() { clicked = true; }
    });
    let node = harness.get_by_role_and_label(Role::Button, "Send");
    node.click();
    harness.run();
    assert!(clicked);
    Ok(())
}

#[test]
fn disabled_button_rejects_click() { /* same shape, enabled = false, assert !clicked */ }
```

Primitive tests are semantic-only. Snapshot comparison has a single authority, `ui_verify::SnapshotStore` (Task 8), so primitive golden images are recorded there rather than through `egui_kittest`'s own snapshot writer. No `kittest.toml` exists; kittest is configured from `VerificationConfig` when it is used at all.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-design --test primitives`
Expected: compile error - `button` not found.

- [ ] **Step 3: Implement one primitive at a time**

For each primitive: allocate with `ui.allocate_exact_size` or `ui.add`, paint only with token colors and token spacing, and register semantics with `response.widget_info(|| WidgetInfo::labeled(...))` (or the appropriate AccessKit role for tabs, search, modal and toast). No numeric literals for size, padding or radius; read them from `TokenSet`.

- [ ] **Step 4: Run the tests after each primitive**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-design --test primitives`
Expected: the new test passes, earlier ones stay green. Repeat until all primitives have a semantic test. Snapshot coverage is added in Task 8 through `SnapshotStore`.

The primitive files (`tabs.rs`, `toolbar.rs`, ...) are foundation-owned. The design-system gallery plan extends them in place with the signatures above (`tabs` uses index selection `&mut usize`; `toolbar` takes only `content`) and never re-creates them.

- [ ] **Step 5: Verify the accessibility invariant**

The harness fails automatically when an input widget has no accessible name; confirm every primitive test passes that check. Then run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-design`
Expected: all tests pass.

- [ ] **Step 6: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add accessible egui design primitives"
```

---

### Task 4: API client with endpoint discovery

**Files:**
- Create: `rust-frontend/crates/ui-api/src/client.rs`
- Create: `rust-frontend/crates/ui-api/src/endpoints.rs`
- Create: `rust-frontend/crates/ui-api/src/error.rs`
- Create: `rust-frontend/crates/ui-api/tests/client.rs`
- Modify: `rust-frontend/crates/ui-api/src/lib.rs`
- Modify: `rust-frontend/crates/ui-api/Cargo.toml` (add `reqwest`, `tokio`, `futures-core`, `url`, `serde_json`, `axum` as dev-dependency)

**Interfaces:**
- Consumes: `ApiSettings` from Task 1.
- Produces:
  - `ui_api::endpoints::{EndpointConfig, EndpointSource}` with `EndpointSource::resolve(settings: &ApiSettings, repo_root: &Path) -> Result<EndpointConfig, ApiError>` and `EndpointConfig { host: String, phoenix_port: u16 }`
  - `ui_api::client::{ApiClient, ApiRequestBuilder}` with:
    - `ApiClient::from_settings(settings: &ApiSettings, repo_root: &Path) -> Result<Self, ApiError>`
    - `ApiClient::for_test(address: std::net::SocketAddr) -> Result<Self, ApiError>` (test-only)
    - `ApiClient::request(&self, method: reqwest::Method, path: &str) -> ApiRequestBuilder`
    - `ApiClient::open_stream(&self, path: &str) -> impl Stream<Item = Result<SseFrame, ApiError>> + Send` (`SseFrame` arrives in Task 5 and is wired there)
    - `ApiClient::get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError>`
    - `ApiClient::base_url(&self) -> &Url`
    - `ApiRequestBuilder::json<T: serde::Serialize>(self, body: &T) -> Self`
    - `ApiRequestBuilder::send<T: DeserializeOwned>(self) -> Result<T, ApiError>`
    - `ApiRequestBuilder::send_empty(self) -> Result<(), ApiError>`
  - `ui_api::error::ApiError::{Configuration, Transport, Status { code: reqwest::StatusCode, path: String }, Decode, Stream}`
  - `ApiSettings::defaults_for_tests() -> Result<ApiSettings, ConfigError>` (test-only helper built from an inline test TOML)

- [ ] **Step 1: Write the failing tests**

```rust
#[tokio::test]
async fn reads_endpoint_from_shared_config() -> Result<(), ApiError> {
    let settings = ApiSettings::defaults_for_tests()?; // from a test TOML, no literals
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let endpoint = EndpointSource::resolve(&settings, &repo_root)?;
    assert!(endpoint.phoenix_port > 0);
    Ok(())
}

#[tokio::test]
async fn server_error_maps_to_status_variant() -> Result<(), ApiError> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?; // port 0: no hardcoded port
    let address = listener.local_addr()?;
    tokio::spawn(async move { axum::serve(listener, axum::Router::new().route("/api/ready", axum::routing::get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }))).await });
    let client = ApiClient::for_test(address)?;
    let error = client.get_json::<serde_json::Value>("/api/ready").await;
    assert!(matches!(error, Err(ApiError::Status { code, .. }) if code == StatusCode::INTERNAL_SERVER_ERROR));
    Ok(())
}

#[tokio::test]
async fn invalid_url_is_a_configuration_error() { /* settings with host "" -> ApiError::Configuration { field: "host" } */ }
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-api --test client`
Expected: compile error - `ApiClient` does not exist.

- [ ] **Step 3: Implement endpoint resolution and the client**

`EndpointSource` reads `PHOENIX_ENDPOINTS_FILE` first (absolute, or repo-root relative), then `settings.endpoints_file` relative to the repository root. It parses `{ "host": ..., "phoenix": ... }` with `serde`. No port literal appears anywhere; the fallback is a `Configuration` error, not a default. `ApiClient` builds `http://{host}:{port}`, a `reqwest::Client` with `settings.request_timeout_ms`, and maps every failure into `ApiError` with the request path attached: `ApiError::Status { code, path }` carries the HTTP status and the requested path everywhere. The request builder covers GET/POST/PUT/PATCH/DELETE with optional JSON bodies; `open_stream` returns the response byte stream decoded through `SseDecoder` (Task 5) under `stream_timeout_ms`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-api --test client`
Expected: `3 passed`.

- [ ] **Step 5: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add API client with shared endpoint discovery"
```

---

### Task 5: SSE decoder from recorded fixtures

**Files:**
- Create: `rust-frontend/crates/ui-api/src/sse.rs`
- Create: `rust-frontend/crates/ui-api/src/models.rs`
- Create: `rust-frontend/crates/ui-api/tests/sse.rs`
- Create: `rust-frontend/tests/fixtures/chat/chat_stream.txt`
- Create: `rust-frontend/tests/fixtures/chat/chat_error.txt`
- Modify: `rust-frontend/crates/ui-api/src/lib.rs`

**Interfaces:**
- Consumes: nothing from earlier tasks except workspace dependencies.
- Produces:
  - `ui_api::sse::{SseDecoder, SseFrame}` with `SseDecoder::new() -> Self`, `fn push(&mut self, chunk: &str) -> Result<Vec<SseFrame>, SseError>`, `SseFrame { event: Option<String>, data: String, id: Option<String> }`
  - `ui_api::models::{ChatEvent, ChatMessage}` with `ChatEvent` variants `Delta { text }`, `ToolCall { id, name, arguments }`, `Reasoning { text }`, `Done { run_id }`, `HistoryLoaded { messages: Vec<ChatMessage> }`, `Error { message }`, `Disconnected { reason }`, `Reconnected { attempt: u32 }`, `Unknown { event, data }`. `ChatMessage` is owned by `ui-api`; `ui-core::chat` re-exports it and never redefines it.
  - `ChatEvent::from_frame(frame: &SseFrame) -> Result<ChatEvent, SseError>`

- [ ] **Step 1: Create fixtures from the old frontend's recorded stream shapes**

Read `frontend/src/lib/chat-stream.ts` and `sse-reducer` (read-only) to learn the event names, then write representative fixture files under `tests/fixtures/chat/` with at least: a normal multi-delta answer, a tool call, a reasoning block, a `done`, a history payload, and an error frame. These files are foundation-shipped: subsystem plans consume them and never redefine them (fixtures are namespaced by subsystem, `tests/fixtures/<subsystem>/<file>`). Never modify the old files.

- [ ] **Step 2: Write the failing tests**

```rust
#[test]
fn parses_recorded_stream() -> Result<(), SseError> {
    let mut decoder = SseDecoder::new();
    let frames = decoder.push(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chat/chat_stream.txt")))?;
    let events = frames.iter().map(ChatEvent::from_frame).collect::<Result<Vec<_>, _>>()?;
    assert!(events.iter().any(|event| matches!(event, ChatEvent::Delta { .. })));
    assert!(events.iter().any(|event| matches!(event, ChatEvent::Done { .. })));
    Ok(())
}

#[test]
fn chunk_boundaries_do_not_change_the_result() -> Result<(), SseError> {
    let source = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chat/chat_stream.txt"));
    let mut decoder = SseDecoder::new();
    let mut frames = Vec::new();
    for chunk in source.as_bytes().chunks(7).map(|bytes| std::str::from_utf8(bytes)) {
        frames.extend(decoder.push(chunk?)?);
    }
    let whole = SseDecoder::new().push(source)?;
    assert_eq!(frames, whole);
    Ok(())
}

#[test]
fn error_frame_becomes_error_event() -> Result<(), SseError> { /* fixture chat_error.txt */ }
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-api --test sse`
Expected: compile error - `SseDecoder` does not exist.

- [ ] **Step 4: Implement the decoder**

Buffers incomplete lines, handles `\r\n` and `\n`, ignores comment lines starting with `:`, accumulates `data:` fields joined by `\n`, dispatches on a blank line, and never loses bytes across chunk boundaries. Unknown event names map to `ChatEvent::Unknown` (forward compatible) rather than an error.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-api --test sse`
Expected: `3 passed`.

- [ ] **Step 6: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add SSE decoder with recorded fixtures"
```

---

### Task 6: Navigation registry and app shell

**Files:**
- Create: `rust-frontend/crates/ui-core/src/section.rs`
- Create: `rust-frontend/crates/ui-core/src/state.rs`
- Create: `rust-frontend/crates/ui-core/src/read.rs`
- Create: `rust-frontend/crates/ui-sections/src/lib.rs`
- Create: `rust-frontend/crates/ui-sections/src/shell.rs`
- Create: `rust-frontend/crates/ui-sections/tests/shell.rs`
- Modify: `rust-frontend/crates/ui-core/src/lib.rs`

**Interfaces:**
- Consumes: `UiConfig`, `CopyCatalog`, `TokenSet` from Tasks 1-3.
- Produces:
  - `ui_core::section::{SectionId, SectionResponse, SectionRegistry, SectionRenderer}` with:
    - `SectionId::new(id: &str) -> Self`
    - `type SectionRenderer = fn(&mut ScreenContext<'_>) -> SectionResponse`
    - `SectionResponse::{None, Navigate(SectionId), Toast(Toast)}`
    - `SectionRegistry::with_builtin() -> Self`
    - `SectionRegistry::register(&mut self, id: SectionId, renderer: SectionRenderer)`
    - `fn resolve(&self, id: &SectionId) -> Option<SectionRenderer>`
  - `ui_core::state::{AppState, ConnectionState, ScreenContext}` with `ScreenContext<'a> { ui: &'a mut egui::Ui, tokens: &'a TokenSet, copy: &'a CopyCatalog, state: &'a mut AppState, limits: &'a LimitsConfig }`
    - `ConnectionState::{Unknown, Connecting, Connected, Reconnecting { attempt: u32 }, Disconnected { reason: String }}`
  - `ui_core::read::ReadState<T>` with `ReadState::{Empty, Loading, Ready(T), Error { message: String }}`
  - `UiConfig::validate_navigation(&self, registry: &SectionRegistry) -> Result<(), ConfigError>`
  - `ui_sections::shell::app_shell(ctx: &mut ScreenContext<'_>)`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn every_navigation_entry_resolves() -> Result<(), ConfigError> {
    let config = UiConfig::defaults()?;
    let registry = SectionRegistry::with_builtin();
    config.validate_navigation(&registry)
}

#[test]
fn unknown_navigation_id_is_a_config_error() -> Result<(), ConfigError> {
    let mut config = UiConfig::defaults()?;
    config.navigation.entries.push(NavigationEntry { id: "does-not-exist".into(), icon: "x".into() });
    let registry = SectionRegistry::with_builtin();
    assert!(matches!(config.validate_navigation(&registry), Err(ConfigError::Validation { .. })));
    Ok(())
}

#[test]
fn clicking_a_rail_item_switches_the_active_section() -> Result<(), Box<dyn std::error::Error>> {
    // Harness::new_ui(app_shell) with a ScreenContext built from shipped config/tokens/copy.
    // get_by_role_and_label(Role::Tab, "Bots").click(); harness.run();
    // assert state.active_section == SectionId::new("bots");
    Ok(())
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-sections --test shell`
Expected: compile error - `app_shell` does not exist.

- [ ] **Step 3: Implement the registry, state and shell**

`SectionRegistry` maps `SectionId` to `SectionRenderer`; `with_builtin` registers exactly the ids shipped in `config/ui.toml` (a test asserts the two sets match) and `register` is the only extension point for subsystem plans. Final navigation ids are `chat, messages, runs, bots, projects, kanban, workflows, forge, workforce, memory, settings, apex, completion, proactive, design-system`; the run inspector is hosted by the `runs` section. `validate_navigation` fails with a dotted field error when a navigation id has no registered renderer or a registered id has no navigation entry. `AppState` holds `active_section: SectionId`, `chat: ChatState` (Task 7), `toasts: Vec<Toast>` and `connection: ConnectionState`. The shell renders the rail from `config.navigation.entries` (ids and icons only, never a hardcoded list; labels come from `copy.get(&format!("nav.{id}"))`), the active section via the registry, and the toast layer capped by `limits.toast_capacity`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-sections --test shell`
Expected: `3 passed`.

- [ ] **Step 5: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add config-driven navigation registry and shell"
```

---

### Task 7: Chat vertical slice (streaming, markdown, virtualized transcript, composer)

**Files:**
- Create: `rust-frontend/crates/ui-core/src/chat.rs`
- Create: `rust-frontend/crates/ui-core/src/composer.rs`
- Create: `rust-frontend/crates/ui-sections/src/chat/mod.rs`
- Create: `rust-frontend/crates/ui-sections/src/chat/transcript.rs`
- Create: `rust-frontend/crates/ui-sections/src/chat/composer.rs`
- Create: `rust-frontend/crates/ui-sections/src/chat/markdown.rs`
- Create: `rust-frontend/crates/ui-sections/tests/chat.rs`
- Create: `rust-frontend/tests/fixtures/chat/thread_history.json`
- Modify: `rust-frontend/crates/ui-sections/src/lib.rs`, `rust-frontend/crates/ui-core/src/lib.rs`

`ui-core/src/chat.rs`, `ui-core/src/composer.rs` and `ui-sections/src/chat/mod.rs` are foundation-owned module roots. The chat plan adds submodules only (for example `ui-sections/src/chat/transcript/*.rs`) and extends these files in place; it never creates `chat/mod.rs` or `composer/mod.rs`.

**Interfaces:**
- Consumes: `ApiClient` (Task 4), `SseDecoder`/`ChatEvent` (Task 5), primitives (Task 3), `ScreenContext` (Task 6).
- Produces:
  - `ui_core::chat::{ChatState, StreamState, ChatStateError}` plus `pub use ui_api::models::ChatMessage;` with `ChatState::apply(&mut self, event: ChatEvent) -> Result<(), ChatStateError>`
  - `ui_core::composer::ComposerState`
  - `ui_sections::chat::{chat_view, transcript, composer, markdown}`
  - `ui_sections::chat::markdown::MarkdownCache` (foundation-owned stateful cache): `MarkdownCache::new(capacity: usize)` and `render(&mut self, ui: &mut Ui, tokens: &TokenSet, text: &str) -> Response`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn history_fixture_populates_messages() -> Result<(), ChatStateError> { /* load tests/fixtures/chat/thread_history.json, apply ChatEvent::HistoryLoaded, assert count/roles */ }

#[test]
fn delta_appends_to_the_streaming_message() -> Result<(), ChatStateError> {
    let mut state = ChatState::default();
    state.apply(ChatEvent::Delta { text: "Hel".into() })?;
    state.apply(ChatEvent::Delta { text: "lo".into() })?;
    assert_eq!(state.streaming_text(), "Hello");
    Ok(())
}

#[test]
fn done_clears_streaming_and_error_marks_the_message() -> Result<(), ChatStateError> { /* ... */ }

#[test]
fn partial_code_fence_does_not_panic() { /* MarkdownCache::new(16).render on "```rust\nfn main(" */ }

#[test]
fn transcript_renders_at_most_the_configured_visible_messages() -> Result<(), Box<dyn std::error::Error>> {
    // 10_000 messages; harness; count realized message nodes via tree; assert <= config.limits.max_visible_messages
    Ok(())
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-sections --test chat`
Expected: compile error - `ChatState` does not exist.

- [ ] **Step 3: Implement state first**

`ChatState::apply` handles `HistoryLoaded`, `ChatEvent::Delta`, `ToolCall`, `Reasoning`, `Done`, `Error`, `Disconnected` and `Reconnected`. A reconnect never duplicates a message id; an error marks the streaming message with the error and keeps its partial text.

- [ ] **Step 4: Implement markdown and transcript**

Markdown: use `egui_commonmark` or `egui_markdown` with a bounded cache (`limits.markdown_cache_entries`) and a heal path for unclosed fences. `MarkdownCache` is defined here once and the chat plan consumes it; it is never redefined. Transcript: `egui_virtual_list` (or `ScrollArea::show_rows` for fixed heights), auto-stick to bottom only while the user is at the bottom, and search highlight capped by `limits.transcript_search_results`.

- [ ] **Step 5: Implement the composer**

Text input, send/stop button from copy keys, Enter/Shift+Enter, queued sends, disabled while offline with an honest tooltip. Calls `ApiClient` and feeds decoded events into `ChatState::apply`.

- [ ] **Step 6: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-sections --test chat`
Expected: `5 passed`.

- [ ] **Step 7: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add streaming chat slice with virtualized transcript"
```

---

### Task 8: Verification harness, diagnostics CLI and deterministic snapshots

**Files:**
- Create: `rust-frontend/crates/ui-verify/src/harness.rs`
- Create: `rust-frontend/crates/ui-verify/src/diagnostics.rs`
- Create: `rust-frontend/crates/ui-verify/src/snapshot.rs`
- Create: `rust-frontend/crates/ui-verify/src/script.rs`
- Create: `rust-frontend/crates/ui-verify/src/bin/phoenix-ui-verify.rs`
- Create: `rust-frontend/crates/ui-verify/tests/diagnostics.rs`
- Create: `rust-frontend/crates/ui-verify/tests/snapshot.rs`
- Create: `rust-frontend/tests/fixtures/screens/bad_overlap.rs`, `bad_clipped_text.rs`, `bad_unnamed_control.rs`, `clean.rs`
- Modify: `rust-frontend/crates/ui-verify/Cargo.toml` (add `egui_kittest` with `wgpu`/`snapshot` features, `image`, `serde_json`)
- Modify: `rust-frontend/crates/ui-verify/src/lib.rs`

**Interfaces:**
- Consumes: `UiConfig`, `SectionRegistry`, `ScreenContext`, `TokenSet`, `CopyCatalog`.
- Produces:
  - `ui_verify::harness::{AppHarness, FrameSummary, TreeNode}` with:
    - `AppHarness::from_config(config_path: &Path) -> Result<Self, HarnessError>`
    - `AppHarness::from_parts(config: &UiConfig, tokens: &TokenSet, copy: &CopyCatalog, state: AppState, reader: Box<dyn FnMut() -> Option<ChatEvent>>) -> Result<Self, HarnessError>`
    - `fn run(&mut self) -> FrameSummary`, `fn click(&mut self, by: kittest::By<'_>) -> Result<(), HarnessError>`, `fn type_text(&mut self, by: kittest::By<'_>, text: &str) -> Result<(), HarnessError>`, `fn image(&mut self) -> Result<image::RgbaImage, HarnessError>`
    - `TreeNode { id: String, role: String, label: Option<String>, rect: [f32; 4], children: Vec<TreeNode> }` (serde; `rect` is `x, y, width, height`)
    - Naming: the wrapper is `AppHarness`; raw `egui_kittest::Harness` keeps its own name and is allowed only for single-widget tests in `ui-design` and for foundation tasks that precede this harness (Tasks 3-7). Every test from Task 8 onward uses `AppHarness`.
  - `ui_verify::diagnostics::{Diagnostic, DiagnosticCode, diagnose}` with:
    - `DiagnosticCode::{Overlap, ClippedText, ZeroSize, DuplicateId, UnnamedControl, Contrast, OffScreen}` with serde `snake_case` names matching `verification.diagnostic_codes`
    - `Diagnostic { code: DiagnosticCode, node_id: String, message: String }`
    - `diagnose(tree: &TreeNode, tokens: &TokenSet, config: &VerificationConfig) -> Vec<Diagnostic>`
  - `ui_verify::snapshot::{SnapshotStore, SnapshotResult, SnapshotError}` with:
    - `SnapshotStore::new(config: &VerificationConfig)`
    - `SnapshotStore::name(&self, subsystem: &str, theme: &str, scale: f32, viewport: &str, state: &str) -> String` (applies `snapshot_name_template`)
    - `SnapshotStore::compare(&self, name: &str, image: &image::RgbaImage) -> Result<SnapshotResult, SnapshotError>`
    - `SnapshotResult::{Matched, Missing { expected: PathBuf }, Created { path: PathBuf }, Mismatched { failed_pixels: usize, diff_path: PathBuf }}` (serde `snake_case`)
  - CLI: `phoenix-ui-verify [--config <path>] [--snap <png>] [--tree <json>] [--script <json>] [--diagnose]`; `--config` is optional and defaults to `rust-frontend/config/ui.toml` resolved from the repository root (documented in `--help`).

- [ ] **Step 1: Write the failing diagnostic tests**

```rust
#[test]
fn overlapping_controls_are_reported() -> Result<(), HarnessError> {
    let tree = fixture_tree("bad_overlap")?;
    let config = UiConfig::defaults()?.verification;
    let codes = diagnose(&tree, &shipped_tokens()?, &config).iter().map(|d| d.code).collect::<Vec<_>>();
    assert!(codes.contains(&DiagnosticCode::Overlap));
    Ok(())
}

#[test]
fn clean_screen_has_no_diagnostics() -> Result<(), HarnessError> {
    let tree = fixture_tree("clean")?;
    let config = UiConfig::defaults()?.verification;
    assert!(diagnose(&tree, &shipped_tokens()?, &config).is_empty());
    Ok(())
}

#[test]
fn unnamed_control_is_reported() { /* bad_unnamed_control */ }
#[test]
fn clipped_text_is_reported() { /* bad_clipped_text */ }
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-verify --test diagnostics`
Expected: compile error - `diagnose` does not exist.

- [ ] **Step 3: Implement the harness and diagnostics**

`AppHarness` wraps `egui_kittest::Harness` built from the real app shell with the shipped config, tokens and copy; `from_parts` accepts a tokens+copy-only app (for example the design gallery) plus a recorded chat event reader. Raw `egui_kittest::Harness` is used only for single-widget tests. `diagnose` walks the AccessKit tree and reports only codes enabled in `config.diagnostic_codes`: interactive rect overlap, text clipped by its parent, zero-size nodes, duplicate ids, unnamed interactive controls, contrast below `config.contrast_ratio_min`, and off-screen interactive nodes.

- [ ] **Step 4: Implement snapshots and the CLI**

`SnapshotStore` is the only snapshot comparator: it resolves `snapshot_dir` from config, formats names with `snapshot_name_template`, compares with `snapshot_threshold`/`snapshot_max_failed_pixels`, and writes `.new.png`/`.diff.png` on failure. `egui_kittest`'s own snapshot writer is not used and no `kittest.toml` exists. Add one primitive snapshot test here (a primary button rendered through `AppHarness`) so `ui-design` gets golden coverage without a second comparator. The CLI loads config, runs the app one frame, and dispatches `--snap`, `--tree`, `--script`, `--diagnose` (all combinable). Exit code 1 when any requested output fails.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-verify`
Expected: all diagnostics and snapshot tests pass.

- [ ] **Step 6: Run the CLI end to end**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo run -p ui-verify --bin phoenix-ui-verify -- --config rust-frontend/config/ui.toml --snap C:\phx-t\shell.png --tree C:\phx-t\shell.json --diagnose`
Expected: exit code 0; both files exist; the JSON tree contains the navigation entries from config.

- [ ] **Step 7: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add agent verification harness, diagnostics and CLI"
```

---

### Task 9: MCP inspection bridge (development feature only)

**Files:**
- Create: `rust-frontend/crates/ui-verify/src/mcp.rs`
- Create: `rust-frontend/crates/ui-verify/tests/mcp.rs`
- Modify: `rust-frontend/crates/ui-verify/Cargo.toml` (optional deps `egui_inspection`, `egui_mcp`, feature `mcp`)
- Modify: `rust-frontend/config/ui.toml` (already has `verification.mcp_port`)

**Interfaces:**
- Consumes: `VerificationConfig`.
- Produces: `ui_verify::mcp::{InspectionBridge, BridgeHandle}` with `InspectionBridge::start(config: &VerificationConfig) -> Result<BridgeHandle, BridgeError>`, `fn port(&self) -> u16`, `fn stop(self)`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn bridge_binds_the_configured_port() -> Result<(), BridgeError> {
    let mut config = UiConfig::defaults()?.verification;
    config.mcp_port = 0; // ephemeral in tests; no hardcoded port
    let bridge = InspectionBridge::start(&config)?;
    assert!(bridge.port() > 0);
    bridge.stop();
    Ok(())
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-verify --features mcp --test mcp`
Expected: compile error - `InspectionBridge` does not exist.

- [ ] **Step 3: Implement the bridge**

Enable `eframe`'s `inspection` feature only under the `mcp` feature, install the `InspectionPlugin`, and expose `egui_inspection_tools` through `egui_mcp`'s router. Align `egui_inspection` to the pinned egui version at execution time; record the resolved pair in `Cargo.lock`. The bridge is compiled out of release builds (`mcp` is never a default feature).

- [ ] **Step 4: Run the test to verify it passes**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-verify --features mcp --test mcp`
Expected: `1 passed`.

- [ ] **Step 5: Document the agent loop**

Add `rust-frontend/docs/agent-loop.md`: run the app with `EGUI_INSPECTION=1`, attach `egui-mcp`, then `widget_tree` -> `click`/`type_text` -> `screenshot` -> `wait_for`. Note the endpoint is unauthenticated and development-only.

- [ ] **Step 6: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add optional MCP inspection bridge for agents"
```

---

### Task 10: Read-only guard, hardcode audit and CI verification script

**Files:**
- Create: `rust-frontend/crates/ui-verify/src/readonly.rs`
- Create: `rust-frontend/crates/ui-verify/src/hardcode.rs`
- Create: `rust-frontend/crates/ui-verify/src/bin/readonly-guard.rs`
- Create: `rust-frontend/crates/ui-verify/src/bin/hardcode-audit.rs`
- Create: `rust-frontend/crates/ui-verify/tests/policy.rs`
- Create: `rust-frontend/scripts/verify.ps1`

**Interfaces:**
- Consumes: `ReadonlyConfig`, `VerificationConfig` from Task 1.
- Produces:
  - `ui_verify::readonly::{evaluate_status, ReadonlyCheck}` with `evaluate_status(paths: &[String], porcelain: &str, baseline: &str) -> ReadonlyCheck` and `ReadonlyCheck::{Clean, Violations(Vec<String>)}`. Baseline entries are pre-existing operator changes and never fail; only porcelain entries absent from the baseline are violations.
  - `ui_verify::hardcode::{audit_source, AuditFinding}` with `audit_source(path: &Path, source: &str, patterns: &[String], allow: &[String]) -> Vec<AuditFinding>`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn modified_reference_frontend_is_a_violation() {
    let check = evaluate_status(&["frontend".into()], " M frontend/src/App.tsx\n", "");
    assert!(matches!(check, ReadonlyCheck::Violations(ref files) if files == &["frontend/src/App.tsx"]));
}

#[test]
fn clean_status_passes() {
    assert_eq!(evaluate_status(&["frontend".into()], "", ""), ReadonlyCheck::Clean);
}

#[test]
fn baseline_entries_are_ignored() {
    let status = " M frontend/src/App.tsx\n";
    assert_eq!(evaluate_status(&["frontend".into()], status, status), ReadonlyCheck::Clean);
}

#[test]
fn new_entry_after_baseline_is_a_violation() {
    let baseline = " M frontend/src/App.tsx\n";
    let status = " M frontend/src/App.tsx\n?? frontend/src/new.ts\n";
    let check = evaluate_status(&["frontend".into()], status, baseline);
    assert!(matches!(check, ReadonlyCheck::Violations(ref files) if files == &["frontend/src/new.ts"]));
}

#[test]
fn banned_color_literal_is_found() {
    let findings = audit_source(Path::new("view.rs"), "let c = Color32::from_rgb(1,2,3);", &["Color32::from_rgb".into()], &[]);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].line, 1);
}

#[test]
fn allowlisted_path_is_skipped() {
    let findings = audit_source(Path::new("tokens_fixture.rs"), "Color32::from_rgb(1,2,3)", &["Color32::from_rgb".into()], &["tokens_fixture.rs".into()]);
    assert!(findings.is_empty());
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-verify --test policy`
Expected: compile error - `evaluate_status` does not exist.

- [ ] **Step 3: Implement the policy functions and binaries**

`readonly-guard` loads `UiConfig`, resolves the repository root, reads `readonly.baseline_file` (a missing baseline is a configuration error naming the path; if it does not exist at kickoff, capture it once from the current `git status --porcelain -- frontend` with operator approval and never regenerate it silently), runs `git status --porcelain -- <paths>` from the repository root and exits 1 listing only new entries. Both binaries accept `[--config <path>]` with the same documented default as `phoenix-ui-verify`. Baseline and status lines are compared as normalized entries (XY status plus path; for renames the destination path). `hardcode-audit` walks `verification.hardcode.paths`, applies the configured regex patterns, honors `allow`, and exits 1 with `file:line: pattern` on findings. Both are thin `main` functions over the tested library functions; no `unwrap`.

- [ ] **Step 4: Write `scripts/verify.ps1`**

```powershell
param([string]$Config = (Join-Path $PSScriptRoot "..\config\ui.toml"))
$ErrorActionPreference = "Stop"
$env:CARGO_TARGET_DIR = "C:\phx-t"
Push-Location (Join-Path $PSScriptRoot "..")
try {
  cargo fmt --all --check
  cargo check --workspace --all-targets -j 1
  cargo rustc --workspace --all-targets -j 1 -- -D warnings
  cargo clippy --workspace --all-targets -j 1 -- -D warnings
  cargo test --workspace -j 1
  $env:RUSTDOCFLAGS = "-D warnings"
  cargo doc --workspace --no-deps -j 1
  cargo check --workspace --no-default-features -j 1
  cargo run -j 1 -p ui-verify --bin readonly-guard -- --config $Config
  cargo run -j 1 -p ui-verify --bin hardcode-audit -- --config $Config
}
finally { Pop-Location }
```

This mirrors the `AGENTS.md` gate list: format, check, `rustc -D warnings`, Clippy `-D warnings`, test, rustdoc `-D warnings`, no-default-features, read-only guard and hardcode audit.

- [ ] **Step 5: Run the tests and the full gate**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-verify --test policy`
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File rust-frontend/scripts/verify.ps1`
Expected: `6 passed`; the script exits 0 on a clean tree.

- [ ] **Step 6: Prove the guard fails on a real change using a temporary git fixture**

Never touch `frontend/`, not even temporarily. Add this test to `tests/policy.rs`:

```rust
#[test]
fn new_change_in_temporary_git_fixture_is_a_violation() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = std::env::temp_dir().join(format!(
        "phoenix-readonly-fixture-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()
    ));
    let guarded = fixture.join("guarded");
    std::fs::create_dir_all(&guarded)?;
    std::fs::write(guarded.join("file.txt"), "original")?;
    run_git(&fixture, &["init", "--quiet"])?;
    run_git(&fixture, &["add", "."])?;
    run_git(&fixture, &["-c", "user.email=fixture@example.invalid", "-c", "user.name=fixture", "commit", "-m", "baseline", "--quiet"])?;
    std::fs::write(guarded.join("preexisting.txt"), "operator work")?;
    let baseline = run_git(&fixture, &["status", "--porcelain"])?;
    std::fs::write(guarded.join("file.txt"), "changed")?;
    let porcelain = run_git(&fixture, &["status", "--porcelain"])?;
    let check = evaluate_status(&["guarded".into()], &porcelain, &baseline);
    std::fs::remove_dir_all(&fixture)?;
    assert!(matches!(check, ReadonlyCheck::Violations(ref files) if files == &["guarded/file.txt"]));
    Ok(())
}

fn run_git(dir: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let output = std::process::Command::new("git").args(args).current_dir(dir).output()?;
    assert!(output.status.success());
    Ok(String::from_utf8(output.stdout)?)
}
```

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-verify --test policy new_change_in_temporary_git_fixture_is_a_violation -- --exact`
Expected: `1 passed`. No file under `frontend/` is read or modified.

- [ ] **Step 7: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): enforce read-only reference frontend and no-hardcode policy"
```

---

### Task 11: Desktop integration (sidecar, tray, autostart, logging, packaging)

**Files:**
- Create: `rust-frontend/crates/ui-app/src/main.rs`
- Create: `rust-frontend/crates/ui-app/src/gateway.rs`
- Create: `rust-frontend/crates/ui-app/src/tray.rs`
- Create: `rust-frontend/crates/ui-app/src/autostart.rs`
- Create: `rust-frontend/crates/ui-app/src/logging.rs`
- Create: `rust-frontend/crates/ui-app/tests/gateway.rs`
- Modify: `rust-frontend/config/ui.toml` (add `[desktop]` values: tray enabled, autostart value name, log directory, sidecar binary name, readiness path, startup timeout)
- Modify: `rust-frontend/Cargo.toml` (workspace deps `tray-icon`, `muda`, `tracing`, `tracing-appender`)

**Interfaces:**
- Consumes: `UiConfig`, `ApiClient`, `app_shell`.
- Produces:
  - `ui_app::gateway::{GatewayIdentity, ExpectedIdentity, ProbeOutcome, Adoption, decide_adoption(...)  -> Adoption}`
  - `ui_app::tray::{Tray, TrayAction}` with `Tray::install(config: &DesktopConfig) -> Result<Tray, TrayError>`
  - `ui_app::autostart::{enable, disable, is_enabled}` driven by `DesktopConfig`
  - `ui_app::logging::init(config: &DesktopConfig) -> Result<WorkerGuard, LogError>`

- [ ] **Step 1: Port the gateway decision table as tests first**

Read `frontend/src-tauri/src/gateway.rs` as reference. Write tests for the exact decisions: no listener -> spawn; matching identity -> adopt; version mismatch -> refuse with a described reason; endpoint mismatch -> refuse; owned child exits -> stop; adopted gateway -> never stop. Use the same `ExpectedIdentity`/`ProbeOutcome` shape.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-app --test gateway`
Expected: compile error - `gateway` module does not exist.

- [ ] **Step 3: Implement gateway management, tray, autostart and logging**

Reimplement (do not copy files) the old shell's behavior in `ui-app`: probe `/api/ready`, adopt or spawn the sidecar named in config, wait for readiness with `startup_timeout_ms`, stop only owned children with the configured grace period. Tray menu items (Open, Start at Login, Restart Engine, Quit) come from copy keys; the Windows Run key value name comes from config. Logging writes to the configured directory with rotation.

- [ ] **Step 4: Wire `main.rs`**

`main` loads config, tokens and copy, initializes logging, starts the gateway, installs the tray, and runs `eframe::run_native` with window settings from config. No literals for sizes, titles, paths or timeouts.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo test -p ui-app`
Expected: all gateway tests pass.

- [ ] **Step 6: Run the app manually**

Run: `$env:CARGO_TARGET_DIR="C:\phx-t"; cargo run -p ui-app`
Expected: a 1400x900 Phoenix window opens, the tray icon appears, and the gateway either adopts a running instance or starts the configured sidecar. Close the window: it hides to tray. Quit from the tray: the owned gateway stops.

- [ ] **Step 7: Commit (only if authorized)**

```powershell
git add rust-frontend
git commit -m "feat(rust-frontend): add desktop shell with sidecar, tray and autostart"
```

---

### Task 12: Subsystem rollout (each item becomes its own detailed plan)

Each subsystem follows the same pattern: read the old React section read-only, port its API models into `ui-api`, port its pure logic into `ui-core` with tests first, build the view with primitives, add kittest flows and snapshots, then add `phoenix-ui-verify` stories.

| Order | Subsystem | Old reference | Key tests |
|---|---|---|---|
| 1 | Chat completion (attachments, approvals, tool calls, reasoning, edit/regenerate, export, search) | `frontend/src/components/chat`, `ChatView.tsx`, `Composer.tsx` | streaming fixtures, approval flow, queued sends, search/export |
| 2 | Bots (roster, detail, settings, models, tools, logs, routines) | `frontend/src/components/bots`, `sections/*` bot files | CRUD flows, validation errors, a11y |
| 3 | Projects and workspace | `sections/ProjectsSection.tsx`, `ProjectInspectorSection.tsx`, `chat-shell/Project*` | project switch, inspector, empty/error states |
| 4 | Kanban | `sections/KanbanSection.tsx`, `lib/kanban*` | drag between columns, keyboard moves, filters |
| 5 | Workflows and Forge | `sections/WorkflowsSection.tsx`, `ForgeSection.tsx` | graph render, step states, cancel/retry |
| 6 | Memory | `sections/MemorySection.tsx` | search, edit, delete, pagination |
| 7 | Team ops, workforce, company, groups | `sections/TeamOpsSection.tsx`, `WorkforceSection.tsx`, `CompanySection.tsx`, `groups/*` | roster, permissions, activity, consistency |
| 8 | Run inspector | `sections/RunInspectorSection.tsx`, `lib/runs-inspector.ts` | run loading, step timeline, error display |
| 9 | Settings, Apex, Completion, Proactive | `sections/SettingsSection.tsx`, `ApexSection.tsx`, `CompletionSection.tsx`, `ProactiveSection.tsx` | form validation, persistence, honesty on missing values |
| 10 | Swarm and delegation UI | `components/agent-ui/*`, `SwarmRunBoard`, `DelegationGraph`, `SubagentList` | board states, graph layout, nested delegation |
| 11 | Design system gallery | `components/design-system/DesignSystemView.tsx` | every primitive rendered with its states |
| 12 | Lion pet, voice controls, browser session gate, debug panel | `lion-pet/*`, `VoiceControls.tsx`, `BrowserSessionGate.tsx`, `DebugPanel.tsx` | reduced motion, permissions, debug gating |

Acceptance for every subsystem: `cargo test --workspace` green, snapshots reviewed, `--diagnose` clean, no new hardcode-audit findings, and the read-only guard reports no new entries - `frontend/` is never touched, and `git status --porcelain -- frontend` is compared against the kickoff baseline `.superpowers/sdd/frontend-baseline.txt` (`readonly.baseline_file`) so only new porcelain entries fail.

---

## Self-Review

- **Spec coverage:** The requirements (new root `rust-frontend/` folder, egui, old frontend read-only, soft coding, agentic verification) map to Tasks 1 (workspace/config), 2 (tokens/copy), 3 (primitives), 4-5 (API/SSE), 6-7 (shell/chat), 8-9 (harness/MCP), 10 (policy enforcement), 11 (desktop), 12 (full surface).
- **Step scan:** Every step names a file, a command or an exact assertion. No "handle edge cases" steps.
- **Type consistency:** `UiConfig`, `TokenSet`, `CopyCatalog`, `ScreenContext`, `SectionRegistry`, `SectionResponse`, `AppHarness`, `DiagnosticCode`, `SnapshotResult`, `ReadonlyCheck` and `AuditFinding` are defined once and referenced by the same names in later tasks.
- **Review Focus:** Each of the five risks owns tests - heal-mode markdown (Task 7), 10k-message cap (Task 7), typed config errors (Task 1), reconnect without duplication (Task 7), per-scale snapshots (Task 8).
- **Proportion:** Foundation tasks are concrete; the 12 subsystems are deliberately one row each because each will be planned separately at kickoff (the same way this plan was scoped).

## Execution Handoff

Plan saved to `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md`. Please review it. Then choose an execution approach: subagent-driven (fresh subagent per task, fresh reviewer between tasks) or native (one session executes all tasks, one final review).
