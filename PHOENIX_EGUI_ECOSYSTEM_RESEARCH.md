# Phoenix egui Ecosystem Research

Status: research record, not an approved plan.
Date: 2026-12-18.
Companion to: `PHOENIX_RUST_FRONTEND_FRAMEWORK_EVALUATION.md`, `PHOENIX_AGENTIC_UI_VERIFICATION_PLAYBOOK.md`.
Scope: what egui offers for Phoenix UI development, agent verification and migration.

## 1. egui at a glance

- Pure-Rust immediate-mode UI library that outputs a triangle mesh plus platform events. It has no OS knowledge; an integration handles windowing, input and painting.
- `eframe` is the official app framework (window, event loop, persistence, native + web).
- Latest release at the time of writing: **egui / eframe 0.38.1** (2026-12-14/15).
- License: MIT OR Apache-2.0. MSRV 1.95 (Phoenix pins Rust 1.99.1, so compatible).
- Renderers: `egui-wgpu` (default) and `egui_glow` (OpenGL).
- Windowing: `egui-winit` on winit 0.30.
- Accessibility: AccessKit integration built in.
- Proven in production by the Rerun Viewer (Rerun sponsors egui; founder Emil Ernerfeldt is Rerun's CTO).
- 1,032 crates depend on egui (dated audit, July 2026); ~4.4M downloads in a trailing 90-day window.

## 2. Official egui crates (same release train)

| Crate | Purpose |
|---|---|
| `egui` | Widgets, layout, panels, windows, popups, menus, text editing, AccessKit output |
| `eframe` | App framework: window creation, event loop, persistence, native and web/WASM |
| `egui-winit` | Windowing and input integration |
| `egui-wgpu` | wgpu renderer and custom render callbacks (`CallbackTrait`) |
| `egui_glow` | OpenGL renderer |
| `epaint` | 2D painting/tessellation, fonts, text layout |
| `ecolor` | Color types, OKLab, color-space conversions |
| `emath` | Geometry primitives |
| `egui_extras` | Tables, strips, date picker, image loaders, syntax highlighting |
| `egui_kittest` | Headless UI test harness and golden snapshots |
| `egui_demo_app` / `egui_demo_lib` | Live widget gallery and reference implementations |

### 2.1 egui_extras 0.38 features

- `TableBuilder` / `Table`: virtualized rows, resizable columns, striping, `TableStyle`, rounded corners and outlines (added 0.38.0).
- `StripBuilder` for fixed/proportional strips.
- `DatePickerButton` behind the `datepicker` feature (jiff).
- Image loaders: file, HTTP, `image` crate (PNG/JPEG/GIF/WebP), SVG via resvg (`svg`, `svg_text`, `svg_images`).
- Syntax highlighting: simple built-in for Rust, C/C++, JS/TS, JSON, Python, shell, SQL, TOML and YAML; full support with `syntect`.

## 3. Rerun-maintained crates (industrial egui components)

| Crate | What it provides |
|---|---|
| `egui_tiles` 0.18 | Tiling layout engine with drag-and-drop, resizing and tabs (used by Rerun) |
| `egui_table` | Table widget designed for millions of rows |
| `egui_inspection_tools` | The tools of egui_mcp without MCP; usable in-process from an embedded agent |
| `egui_mcp` 0.4 | MCP server to inspect and drive live egui apps |
| `kittest_inspector` | Inspector UI over egui apps and tests |

## 4. Community ecosystem (surveyed December 2026)

### 4.1 Layout and containers

- `egui_dock` 0.21.1 (August 2026, on egui 0.36): tabs and docking. It has no 0.37+ release; `egui_stack` continues it on egui 0.37 with floating native windows.
- `egui_tiles` 0.18: tiling, tabs, grids, drag-and-drop.
- `egui_flex`: flexbox layout.
- `egui_taffy`: CSS block, flexbox and grid layout.
- `egui_virtual_list`: variable-height virtual scrolling with caching and custom layouts.
- `egui_infinite_scroll`: infinite scroll on top of the virtual list.

### 4.2 Widgets and app plumbing

- `egui_commonmark` 0.27 (December 2026): CommonMark/GitHub markdown viewer.
- `egui_markdown`: markdown label with streaming "heal" mode for LLM output, tables, images and syntax highlighting.
- `egui_dnd`: drag-and-drop sorting.
- `egui_form`: form validation and field widget.
- `egui_json_tree`: interactive JSON visualization with search.
- `egui_plot` 0.38: interactive 2D plotting.
- `egui_pull_to_refresh`, `egui_router` (SPA routing with transitions), `egui_hooks` (React-like hooks), `egui-async`, `egui_inbox` (cross-thread messages into the UI), `egui_suspense` (loading/error/retry states), `egui_thumbhash` (image placeholders).
- `EguiStruct` (derive UI from structs), `egui_inspect`, `egui_hotkey`, `egui_layout_job_macro`.

### 4.3 Pre-built windows

- `egui-file-dialog`, `egui_file`, `egui_logger`, `egui_modal`, `egui_code_editor` (line numbers + syntax highlighting), `egui-notify`, `egui-toast`.

### 4.4 Node graphs and diagrams

- `egui_graph`: model-agnostic node editor with sockets, bezier edges, multi-select, optional layered auto-layout, zoom/pan.
- `egui-snarl`, `egui_node_graph`, `egui_node_editor`, `egui_graph_edit`.

### 4.5 Charts and data visualization

- `egui_plot` 0.38 (lines, bars, boxes, heatmaps, linked axes).
- `egui-customplot` 0.1.1 (November 2026): 3D surfaces, contours, Sankey, radar, treemap, sunburst, Gantt, live waveform and streaming helpers.
- `egui-workbench`: matplotlib-style Plot/Plot3D with hover, analysis fits and SVG/PNG export.

### 4.6 Maps

- `walkers` 0.68 (December 2026): slippy map widget (Leaflet-like) for OpenStreetMap, Mapbox, PMTiles offline tiles and vector tiles with MapLibre-style styling over wgpu. MSRV 1.95.

### 4.7 Theming, icons, styling

- `iconflow`: 10+ embedded icon packs (Lucide, Tabler, Phosphor, Heroicons, Bootstrap and more) with a type-safe API.
- `egui-phosphor`, Catppuccin theme, `egui-aesthetix`, `egui_styled` (Tailwind-style variants, design tokens), `egui_colors`.

### 4.8 Component libraries

- `egui-pop`: workbench/layout, data views (tree, table, log, timeline, plot), editors (text/code with folding, markers, search), terminal, node graph, image tools, thumbnails, video.
- `egui-workbench`: chart components and 3D plotting.

### 4.9 Custom graphics inside egui

- `egui_wgpu::CallbackTrait`: `prepare` (per callback, update buffers/uniforms), `finish_prepare` (once), `paint` (record draw commands in egui's render pass).
- You can also start your own render pass with a depth texture in `prepare` and blit the result in `paint` - the documented route to real 3D with depth.
- Alternative: render to a texture and display with `ui.image()`.
- `egui-gizmo`: 3D transform gizmo widget.
- The `custom3d_wgpu` demo in the egui repo is the reference example.

## 5. Integrations and targets

| Target | How |
|---|---|
| Windows, macOS, Linux | `eframe` (native) |
| Android | `eframe` (documented support) |
| WebAssembly | `eframe` using WebGPU (falling back to WebGL2) |
| Bevy game engine | `bevy_egui` 0.43 (AccessKit, multi-window, split-screen, paint callbacks) |
| Other windows/backends | `egui-sdl2`, `egui-miniquad`, `egui_glow` + winit directly |
| Embedded Linux | `eboard` (eframe-like over DRM/KMS, fbdev, GLES or CPU) |
| ESP32 | std + ESP-IDF path only; `no_std` is not officially supported |

### 5.1 Web limitations (from eframe's own docs)

- No page search like a normal web page.
- Screen-reader support on web is experimental; AccessKit has no web adapter.
- Mobile text editing and on-screen keyboard are weaker than a normal web app.
- No browser color/font integration.

## 6. Agent and test tooling

| Tool | Role |
|---|---|
| `kittest` 0.5 | Framework-agnostic queries over an AccessKit tree: by label, role, value, predicate; node actions (`click`, `click_accesskit`, `focus`, `scroll_to_me`, `type_text`) |
| `egui_kittest` 0.38.1 | Headless egui harness on kittest: snapshots (wgpu + snapshot features), `kittest.toml` thresholds, per-OS overrides, `UPDATE_SNAPSHOTS=true`, MP4 recording, automatic failure on unnamed input widgets, painted-alignment check |
| `egui_inspection` 0.37 | Wire protocol served by `InspectionPlugin`; request/response: tree, events, screenshot, resize |
| `egui_mcp` 0.4 | MCP server exposing the protocol to agents: `widget_tree`/`get_widget`, `click`/`hover`/`drag`/`scroll`, `type_text`/`press_key`, `screenshot`, `resize`, `wait_for`, `batch` |
| `egui_inspection_tools` | Same tools without MCP, callable in-process |
| `kittest_inspector` | Visual inspector over the same protocol |

Enable in an app: `eframe/inspection` feature plus `EGUI_INSPECTION=1` at runtime (binds 127.0.0.1:5719 by default; off when unset, so production-safe). Screenshots require a rendered frame; tree reads and input injection work in the background.

Note: the egui inspection endpoint bypasses authentication by design. Use it in development builds only, never in shipped applications.

## 7. What Phoenix can map from the current React frontend

| Current surface | egui counterpart |
|---|---|
| App shell, rail, docking panels | `eframe` + `egui_stack`/`egui_tiles`/`egui_dock` |
| Chat transcript with streaming | `egui_virtual_list` + `egui_markdown` (heal) |
| Markdown messages, tables, code blocks | `egui_commonmark`, `egui_extras` syntax highlighting |
| Tool pills, approval cards, forms | core widgets + `egui_form` |
| Bots/projects/kanban/workflow sections | core widgets + `egui_dnd`, `egui_table`, `egui_graph` |
| Memory/run inspector tables | `egui_extras::Table`, `egui_table` |
| Charts/metrics | `egui_plot`, `egui-customplot` |
| Command palette, modals, toasts | `egui_modal`, `egui-notify`/`egui-toast` |
| Icons (lucide-react) | `iconflow` (Lucide pack) |
| HTML artifacts / previews | `egui_webview` (`EmbeddedView`) on Windows WebView2 |
| Debug panel (`?debug`) | egui inspection + `kittest_inspector` |
| Playwright E2E | `egui_kittest` flows + `egui_mcp` live runs |
| Tailwind design tokens | `egui_styled`-style tokens + a Phoenix theme crate |

## 8. Practical caveats

1. **Version lockstep.** Third-party crates often trail egui by one release (egui_dock is on egui 0.36; egui_stack continues on 0.37; egui_commonmark 0.27 is on 0.38). Upgrade the whole family together and pin exact minors.
2. **Immediate-mode cost.** Virtualize long lists, cache textures and text layouts, and use `request_repaint_after` when idle to avoid spinning the CPU.
3. **Accessibility is only as good as widget registration.** Custom-painted widgets must add AccessKit nodes or they are invisible to both screen readers and kittest.
4. **No hot reload.** egui has inspection and snapshots, but not Subsecond-style live patching. Expect rebuild-run loops (incremental builds are fast: 1-2 s for small crates in the ecosystem audit).
5. **Visual polish is your work.** egui deliberately does not imitate native controls; a Phoenix design system is required.
6. **Web/mobile are secondary.** The strongest experience is native desktop, which matches Phoenix.

## 9. Sources

- https://github.com/emilk/egui - egui repository, README, changelog
- https://docs.rs/egui/0.38.1 - egui API
- https://docs.rs/egui_extras/0.38.0 - egui_extras features
- https://github.com/emilk/egui/wiki/3rd-party-egui-crates - ecosystem catalog
- https://github.com/rerun-io/egui_crates - egui_tiles, egui_table, egui_mcp, tools
- https://github.com/lucasmerlin/hello_egui - egui_dnd, virtual list, router, form
- https://crates.io/crates/kittest - kittest
- https://github.com/emilk/egui/tree/master/crates/egui_kittest - egui_kittest
- https://github.com/rerun-io/kittest_inspector - inspector
- https://github.com/quazardous/egui_stack - docking continuation
- https://github.com/quazardous/egui-pop - component library
- https://github.com/podusowski/walkers - map widget
- https://docs.rs/egui-wgpu/latest/egui_wgpu/trait.CallbackTrait.html - wgpu callback API
- https://github.com/vladbat00/bevy_egui - Bevy integration
- https://github.com/emilk/egui/blob/main/crates/eframe/README.md - eframe and web limitations
- https://docs.rs/eboard/latest/eboard - embedded Linux backend
- https://github.com/emilk/egui/issues/5735 - no_std issue
- https://accesskit.dev - AccessKit
