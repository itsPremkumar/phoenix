# Phoenix Rust-native Frontend Framework Evaluation

Status: research record, not an approved plan.
Date: 2026-12-18.
Scope: replacing the React/Tauri frontend with a pure-Rust native UI that an AI agent writes, inspects and fixes.
Companion: `PHOENIX_EGUI_ECOSYSTEM_RESEARCH.md` (egui crates, tooling and Phoenix feature mapping) and `PHOENIX_AGENTIC_UI_VERIFICATION_PLAYBOOK.md` (agentic UI verification, bug discovery and fix loop).

## 1. Requirements

The frontend must be:

1. Pure-Rust native UI (no HTML/JS frontend to maintain; an embedded system webview for agent-generated content is acceptable only as a rendering surface, not as the app UI).
2. Survivable by an AI agent: the agent must be able to render the UI, inspect the widget tree, inject input, take screenshots, find defects and keep regression tests.
3. Complete enough for a large product surface: chat with streaming, markdown, bots, projects, kanban, workflows, memory, settings, run inspector, swarm/delegation views, tables, forms, dialogs, docking.
4. Fast under load (long transcripts, large tables).
5. Windows-first (the current development host), while staying portable.
6. Buildable on Phoenix's pinned Rust 1.99.1.

## 2. Current frontend measured (frontend/src)

| Metric | Value |
|---|---|
| `.tsx` files | 249 |
| `.ts` files | 237 |
| TypeScript/TSX lines | ~169,000 (105,463 TSX + 63,656 TS) |
| CSS lines | 1,472 |
| Largest file | `ChatView.tsx` - 5,028 lines |
| Other large files | `TeamOpsSection` 2,697; `ProjectsSection` 2,661; `KanbanSection` 2,641; `WorkflowsSection` 2,464; `MemorySection` 2,450; `Composer` 1,968 |
| Stack | React 19, react-router 7, Tailwind, react-markdown + remark-gfm, lucide-react, qrcode/jsqr, Tauri 2 |
| Existing verification | 237+ unit test files (`node --test`) and Playwright E2E (`five-systems`, `runtime`, `ui-surfaces`) |

This is a full agent workspace, not a small dashboard. Widget breadth and agent verifiability matter more than micro-benchmarks.

## 3. Agent verification capabilities per framework

| Framework | Headless PNG | Semantic tree | Scripted input | Live MCP | Visual regression | UI diagnostics | Hot reload / preview |
|---|---|---|---|---|---|---|---|
| Iced 0.14 | Yes: `iced_test` screenshot, headless runtime | Yes: widget tree/selectors; iced-mcp a11y tree | Yes | Yes: iced-mcp | Yes: `screenshot_diff`, baselines | Yes: diagnose overlaps/clipping/text overflow/duplicate ids; audit unnamed controls | Yes: hot reload |
| egui 0.38 | Yes: kittest headless; live screenshot needs a window | Yes: AccessKit tree | Yes: events | Yes: egui_mcp 0.4 | Yes: kittest snapshots | Partial: a11y-name check, alignment check; no overlap/clip report | No hot reload (inspection only) |
| GPUI 0.3 | Partial: headless on macOS/Linux; D3D11 capture landed on Windows upstream | Yes: AccessKit + element refs | Yes: `simulate_*` | Yes: gpui-agent | Yes: gpui-shot, gpui-visual-test, GPUI Kit goldens | Partial: annotated screenshots | Yes: Subsecond hot reload |
| Slint 1.19 | Yes: testing backend, headless MCP screenshots | Yes: UI tree | Yes: click/drag/type | Yes: embedded MCP server | Partial: testing API | No | Yes: live preview; inline AI chat preview |
| Rune 0.0.1 | Yes: deterministic `--snap` | Yes: `--tree` incl. a11y | Yes: `--script` | No: CLI only | Partial: external diff | No | Not documented |
| fenestra 0.41 | Yes: deterministic headless | Yes: query via MCP | Yes: interact | Yes: fenestra-mcp (14 tools) | Yes: golden tests | Partial: verify | Yes: live preview |
| Xilem/Masonry 0.5 | Yes: Vello CPU screenshots | Yes: AccessKit | Yes: TestHarness | No | Yes: golden tests | No | No |
| Freya 0.5 | Not confirmed | Yes: devtools inspector | Partial | No | Partial | No | Yes: hot reload |
| Makepad 2.0 | Not found | Partial: Studio inspector | Partial | No | No | No | Yes: agent live-edits running app |
| zgui 0.1 | Yes: headless platform | Yes: a11y tree | Partial | No | Partial | No | No |
| Dioxus Native 0.8a | Not confirmed | Yes: DOM tree | Partial | No | Partial | No | Yes: Subsecond hot reload |
| Vizia / Ribir / Floem | No agent tooling found | Partial | Partial | No | No | No | No |

## 4. AccessKit and kittest (the shared foundation)

### AccessKit

- Cross-platform, cross-language accessibility infrastructure for toolkits that draw their own widgets.
- Latest core: `accesskit` 0.25.2 (2026-10-25), MSRV 1.87.
- Adapters: Windows UI Automation (`accesskit_windows` 0.34), macOS NSAccessibility (`accesskit_macos` 0.27.3), Unix AT-SPI over zbus (`accesskit_unix` 0.22.1), Android, iOS, plus the recommended `accesskit_winit` 0.34 adapter.
- Data model: `Node`, `Role` (182 roles), `Action` (22 actions), `TreeUpdate { nodes, tree, tree_id, focus }`, `ActionRequest`.
- The toolkit pushes incremental tree updates; the platform adapter retains the full tree. This suits immediate-mode toolkits with stable element IDs.
- `accesskit_consumer` is the platform-independent tree store and the basis of kittest, egui_kittest and masonry_testing.
- Integrated by Bevy, egui, Freya, Slint and Xilem; GTK 4.18 also has an AccessKit backend.

Why it matters: the same semantic tree serves the screen reader, the test suite and the AI agent. One tree, three consumers.

### kittest

- Framework-agnostic GUI testing library powered by AccessKit, inspired by JavaScript Testing Library.
- Latest: `kittest` 0.5.0 (2026-10-05), depending on `accesskit ^0.25` and `accesskit_consumer ^0.39`.
- Queries: `get_by_label`, `get_by_label_contains`, `get_by_role`, `get_by_role_and_label`, `get_by_value`, `get_by(predicate)`, plus `query_*`, `get_all_*`, `query_all_*`.
- `By` filter: label, label_contains, include_labels, predicate, role, value, recursive.
- Node operations: `click()`, `click_accesskit()` (dispatches `Action::Click` without pointer synthesis, can target invisible widgets), `focus()`, `scroll_to_me()`, `type_text()`, `value()`, `is_focused()`.
- Integrations: `egui_kittest` (official) and `masonry_testing` (Xilem/Masonry); any AccessKit-emitting framework can add one.

### egui_kittest 0.38.1

- Headless egui `Harness` (no window).
- Snapshot testing with `wgpu` + `snapshot` features; `kittest.toml` controls threshold (default 0.6 weighted YIQ distance), `max_failed_pixels` (default 0) and per-OS overrides; update with `UPDATE_SNAPSHOTS=true`.
- Since 0.37: fails the test when an input widget has no accessible name (an automatic UI/UX bug detector).
- Snapshot alignment check for nearly-centered painted rows.
- MP4 recording of tests with `KITTEST_RECORD=1` (requires ffmpeg).

Caveats: AccessKit only describes widgets that register accessibility nodes, so custom-painted canvas content is invisible unless nodes are added manually. Absent properties read as "not exposed", not "false". Snapshot tests verify visuals, not behavior.

## 5. Framework inventory (latest versions, December 2026)

### 5.1 egui - 0.38.1 (2026-12-14)

- Immediate mode, wgpu/glow renderers, eframe, AccessKit, Windows/macOS/Linux/Android/Web. MSRV 1.95.
- Recent: `EmbeddedView` + `egui_webview` (WebView2 on Windows, WKWebView on macOS, CEF on Linux), inspection protocol + egui_mcp, classes/theme plugins, colored emoji/glyph support, completion popup, table/grid styles.
- Ecosystem: egui_extras, egui_dock, egui_tiles, egui_commonmark, egui_markdown (streaming/`heal`), egui_plot, egui_table, egui_ltreeview, egui-modal, egui-code-editor, egui_term and more.
- Benchmarks: 0.72 ms per 1k live elements (linear); 25.4 ms hover at 33k elements; ~19 KB/row; best page-switch and restore times in the zortax benchmark; ~1.35 ms CPU/frame simple scene (CPUI, M4 Pro).
- Agent: official inspection protocol + egui_mcp; no overlap/clip diagnostics.

### 5.2 Iced - 0.14.0 (2025-12-07); 0.15 in development

- Elm architecture, pure Rust, wgpu + tiny-skia, Windows/macOS/Linux/Web. 0.14 MSRV 1.88; 0.15-dev MSRV 1.93.
- 0.14: reactive rendering, markdown widget, lazy, table/grid, animation API, hot reloading, time-travel debugger (comet), headless and E2E testing, IME.
- Benchmarks: 1.4 ms hover at 3.5k, 3.2 ms at 33k, 0% missed refreshes, fastest resize/restore, ~22 KB/row. CPUI: ~1.5 ms CPU/frame simple scene.
- Agent: official `iced_test` + third-party iced-mcp with the richest diagnostic surface.
- Gaps: no AccessKit in iced itself; table widget not virtualized; thinner ecosystem.

### 5.3 GPUI + GPUI Kit - GPUI 0.3.0 (2026-12-09); gpui-component 1.0

- Zed's GPU UI framework, now its own Apache-2.0 repository. Metal, DirectX 11, wgpu, WebAssembly; flexbox layout; declarative views without a virtual DOM; AccessKit; Subsecond hot reload; experimental iOS.
- GPUI Kit: 75+ documented desktop components, editor, tables, charts, WebView via gpui-wry, used in Longbridge Pro.
- Benchmarks: fastest startup (152 ms median) and best scroll p99 (8.29 ms) in the macOS 5-toolkit bake-off; steep linear cost at 33k elements (118.9 ms hover, needs view caching); 2.02-2.16 ms CPU/frame simple scene (CPUI); 4.3 MiB stripped binary in one ecosystem report.
- Agent: official skills, gpui-agent MCP, gpui-shot, gpui-visual-test, GPUI Kit headless tests. Check the Windows headless path on the pinned version; some Kit docs still skip Windows pixel tests.

### 5.4 Slint - 1.19.1 (2026-11-24)

- Declarative `.slint` DSL + Rust logic; own renderers (FemtoVG, software, Skia, Qt, experimental Vello); desktop to MCU; Android/iOS; AccessKit default; live preview and LSP. MSRV 1.95.
- 1.19: project files, editions, Flexbox layout, spring animations, backdrop blur, inline AI plugin preview (Codex/Claude Code/Copilot), agent skill shipped in the crate.
- Benchmarks: FemtoVG ~0.6-0.7 ms CPU/frame simple scene (best in CPUI); software renderer too slow at large sizes.
- License: GPL-3.0, royalty-free 2.0, or commercial.

### 5.5 Rune - 0.0.1, pre-release (anomalyco/rune, created 2026-10-22)

- Anomaly's (OpenCode) native GPU Rust UI framework with its own renderer, text engine, Taffy layout and analytic springs; keyed retained element tree; plain-Rust state.
- GPU: native Metal backend on Apple via `wgpu::custom`; wgpu elsewhere (D3D12 + WARP fallback on Windows, Vulkan on Linux, WebGPU on web, Android/iOS).
- Platforms: macOS, Windows, Linux, iOS, Android, web; desktop and Android built, iOS in progress, web experimental. AccessKit, native IME bridges, text editing.
- Agent-native: every app runs headless on a deterministic virtual clock; `--snap` PNG, `--tree` element/accessibility tree, `--script` input replay, `--trace` motion. Repo ships AGENTS.md and agent-oriented docs.
- Toolchain: `rust-toolchain.toml` pins 1.99.1, the same as Phoenix.
- Components: rune-kit, OpenCode theme, `rune-ui` dev snapshots on crates.io. MIT licensed.
- Community: ~11.2k stars, 526 forks, 15 contributors, 142 open issues, last commit 2026-12-17. No tagged release; pin a `dev` rev.

### 5.6 Freya - 0.5.4 stable / 0.6 alpha

- Skia-rendered declarative native UI with its own reactive core since 0.4. Docking, devtools, markdown, charts, terminal, canvas/shaders, HTML rendering via Blitz (no JS), hot reload, AI skill.
- Benchmarks: fast hover (1.9 ms at 3.5k) but slow mass-restore (2.7 s for 3,000 rows) and ~82 KB/row.

### 5.7 Makepad - 2.0

- GPU/shader-first UI with a live-editable DSL; desktop/mobile/web. Agent can edit the running app through the Relax JIT; Shift+F10 sends annotated on-screen requests; agent skills. Niche DSL, small widget ecosystem, high power usage.

### 5.8 Xilem 0.5.0 / Masonry 0.5.0 / Vello 0.12.1

- Linebender's SwiftUI-inspired reactive views over a retained Masonry widget tree; Vello GPU renderer; Parley text; AccessKit; new layout system, subwindows, property cascading.
- Masonry 0.5 declares MSRV 1.100, above Phoenix's pinned Rust 1.99.1. Pre-alpha widget set.

### 5.9 Dioxus - 0.7.12 stable / 0.8.0-alpha.4

- React-like RSX, signals, full-stack, Subsecond hot reload. Desktop/mobile use a webview by default; Dioxus Native renders HTML/CSS with Blitz + wgpu (experimental, Blitz 0.3 beta). Best choice if you want to keep an HTML/CSS mental model without a browser.

### 5.10 fenestra - 0.41.0

- Pure-Rust GUI (winit + wgpu + Vello + Parley + Taffy) explicitly "built for the agent loop": deterministic headless PNG rendering, `fenestra/1` JSON authoring, A2UI v0.9 native renderer, `fenestra-mcp` with 14 render/query/interact/verify tools, motion filmstrips. Very young, small widget kit.

### 5.11 zgui - 0.1.0 (2026-10-15)

- Signals from Leptos `reactive_graph`, real CSS via Stylo, incremental layout/text/paint, wgpu + Vello, AccessKit, Windows/macOS/Linux/headless. Topped the zortax benchmark (author is zgui's author - bias caveat). 0.1 with one maintainer.

### 5.12 Vizia - 0.4.0

- Declarative/reactive with CSS-like stylesheets, Skia, AccessKit, morphorm layout, VirtualTable, baseview backend for audio plugins. Worst at-scale numbers in the December benchmark (182 ms hover at 33k).

### 5.13 Ribir - 0.4.0-alpha.65

- Non-intrusive model-driven declarative framework, wgpu, Parley text, Material 3. Alpha for two years; last release 2026-04-21; no AccessKit.

### 5.14 Floem - 0.2.0 (stale)

- Lapce's fine-grained reactive UI. crates.io release stale for 20+ months, git pin needed, no accessibility, 376 KB/row in the benchmark.

## 6. Final ranking

Weights: agent bug loop 35%, widget coverage 25%, raw speed 15%, stability 15%, Windows 10%. Scores 1-5.

| Rank | Framework | Agent loop | Widgets | Speed | Stability | Windows | Weighted |
|---|---|---|---|---|---|---|---|
| 1 | egui 0.38.1 | 4.5 | 5.0 | 3.0 | 4.0 | 5.0 | 4.38 |
| 2 | Iced 0.14.0 | 5.0 | 3.5 | 5.0 | 3.5 | 4.5 | 4.35 |
| 3 | Slint 1.19.1 | 4.0 | 4.0 | 3.5 | 5.0 | 4.5 | 4.13 |
| 4 | GPUI 0.3 + Kit | 4.0 | 4.5 | 4.5 | 3.0 | 4.0 | 4.05 |
| 5 | Rune 0.0.1 | 4.5 | 3.0 | 4.5 | 1.0 | 3.5 | 3.50 |
| 6 | fenestra 0.41 | 5.0 | 2.0 | 4.0 | 1.5 | 4.0 | 3.30 |
| 7 | Freya 0.5.4 | 2.5 | 4.0 | 3.5 | 3.0 | 4.0 | 3.25 |
| 8 | Makepad 2.0 | 3.5 | 2.5 | 4.0 | 2.5 | 3.5 | 3.15 |
| 9 | Dioxus Native 0.8a | 3.0 | 3.5 | 3.0 | 2.0 | 4.0 | 3.05 |
| 10 | Xilem/Masonry 0.5 | 3.0 | 2.0 | 4.0 | 1.5 | 4.0 | 2.75 |
| 11 | zgui 0.1.0 | 2.0 | 2.0 | 5.0 | 1.0 | 3.5 | 2.55 |
| 12 | Vizia 0.4.0 | 1.5 | 3.5 | 2.0 | 3.0 | 4.0 | 2.55 |
| 13 | Ribir 0.4a | 1.0 | 2.5 | 3.0 | 1.5 | 4.0 | 2.10 |
| 14 | Floem 0.2.0 | 1.0 | 2.5 | 3.0 | 1.0 | 4.0 | 1.90 |

The top two are statistically tied; weights decide. If the only criterion is "agent can find and fix the most UI/UX bugs", Iced is first. If the criterion is "most suitable for rewriting Phoenix", egui is first.

## 7. Recommendation

Primary: **egui 0.38.1**.

Reasons:
1. Largest ready widget ecosystem, which is the biggest de-risker for 169k lines of UI.
2. Official agent inspection loop (`egui_inspection` + `egui_mcp`) and headless snapshot/a11y harness (`egui_kittest`).
3. Best native markdown/streaming and webview embedding for AI content.
4. Windows-first, AccessKit, MSRV 1.95 fits Rust 1.99.1.

Parallel spike: **Iced 0.14 + iced-mcp** on the chat screen. Iced has the strongest autonomous bug-finding surface and the best at-scale benchmark numbers, but a thinner widget ecosystem and no OS-level accessibility yet.

Not now:
- Rune: strategic spike only (0.0.1, no release).
- GPUI: alternative if polished desktop feel outweighs pre-1.0 churn.
- Xilem/Masonry: blocked by MSRV 1.100 vs Phoenix 1.99.1.
- Floem/Ribir/Vizia: insufficient agent tooling and/or maintenance.

## 8. Verification harness to build alongside the rewrite

1. Golden screenshot tests per screen with `egui_kittest` (commit PNGs, `UPDATE_SNAPSHOTS=true` only for deliberate changes).
2. Live MCP loop: run with `EGUI_INSPECTION=1`, attach `egui_mcp`, query the AccessKit tree, click by label/role, screenshot, assert.
3. Port the existing Playwright flows (`five-systems`, `runtime`, `ui-surfaces`) into scripted Rust UI tests with tree/state assertions.
4. Add a `phoenix-ui-diagnose` crate: overlapping rects, clipped text, zero-size widgets, duplicate ids, unnamed controls (egui lacks iced-mcp's diagnostics).
5. Keep backend API contract tests unchanged; port the 237 unit test files as Rust logic tests.
6. Keep AI-generated rich content on an A2UI or embedded WebView2 surface.

## 9. Migration outline

1. Keep the Rust backend and HTTP/SSE API.
2. Create `crates/phoenix-ui` (egui + egui_extras + egui_dock) and `phoenix-ui-design` (tokens, primitives).
3. Port the shell: AppRail, ChatShell, ThreadSidebar, Composer, MessageItem + markdown.
4. Port one section at a time (bots, projects, kanban, workflows, memory, settings...), each with golden screenshots before moving on.
5. Replace the Tauri UI window with a native egui window; keep backend binary packaging.
6. Keep the React frontend runnable until parity; delete only after the Rust UI passes the ported flows.

## 10. Caveats

- Benchmarks disagree and each comes from one machine and one app. The zortax benchmark author develops zgui; the CPUI comparison is a small scene on an M4 Pro; the startup bake-off is macOS-only.
- GPUI Windows headless support has conflicting reports: upstream release notes say D3D11 capture landed, while some GPUI Kit docs still skip Windows pixel tests. Verify against the pinned version.
- One report says GPUI 0.3 requires nightly Rust; the GPUI README says it tracks stable with nightly only for multithreaded web builds. Verify before adopting.
- Rune's speed is only measured on a simple scene; it has no public large-tree benchmark.
- Star counts measure interest, not production use.
- Framework versions move fast; recheck crates.io before starting.

## 11. Sources

- https://github.com/emilk/egui - egui releases and changelog
- https://docs.rs/crate/egui_mcp/latest - egui_mcp 0.4.0
- https://docs.rs/egui_kittest - egui_kittest harness and snapshots
- https://github.com/iced-rs/iced - Iced 0.14 release notes
- https://github.com/allient/iced-mcp - iced-mcp tools and diagnostics
- https://github.com/zed-industries/gpui - GPUI 0.3.0
- https://gpui.rs/docs/concepts/testing/ - GPUI testing
- https://github.com/wsp-labs/gpui-agent - GPUI agent MCP
- https://github.com/Ziinc/gpui-visual-test - GPUI visual tests
- https://github.com/AprilNEA/gpui-shot - GPUI screenshot goldens
- https://github.com/longbridge/gpui-kit - GPUI Kit components
- https://slint.dev/blog/slint-ai-plugin - Slint AI plugin
- https://docs.slint.dev/latest/docs/rust/i_slint_backend_testing - Slint testing backend MCP
- https://github.com/anomalyco/rune - Rune UI framework
- https://github.com/freya-rs/freya - Freya
- https://makepad.rs - Makepad
- https://linebender.org/blog/xilem-masonry-050 - Xilem/Masonry 0.5
- https://github.com/DioxusLabs/dioxus - Dioxus
- https://github.com/richer-richard/fenestra - fenestra
- https://zgui.zortax.de - zgui
- https://www.vizia.dev - Vizia
- https://ribir.org - Ribir
- https://github.com/lapce/floem - Floem
- https://accesskit.dev/how-it-works - AccessKit
- https://docs.rs/kittest/latest/kittest/ - kittest
- https://blog.zortax.de/posts/benchmarking-gui-frameworks - December 2026 GUI benchmark
- https://cpui.io/guides/performance - CPUI cross-framework measurements
- https://github.com/GoldStrikeArch/rust-gui-desktop-ecosystem-state - Rust GUI desktop ecosystem report
- https://gpui-starter.freeoxide.com/blog/gpui-vs-rune/ - GPUI vs Rune analysis
- https://github.com/richer-richard/fenestra - agent-loop UI stack
- https://a2ui.org - Agent-to-UI protocol
