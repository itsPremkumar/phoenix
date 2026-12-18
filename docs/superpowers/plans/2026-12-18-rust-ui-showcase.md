# Rust UI Framework Showcase - Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the *same* complex single page in every famous Rust native UI framework, one subfolder per framework, so the operator can visually compare how each framework looks and feels.

**Architecture:** A new root-level `rust-ui-showcase/` project. `shared/` holds the single page specification, all content strings, the deterministic data set, the palette and the window-capture script. Each framework folder is an independent Cargo project that reads the shared spec and produces the same layout and interactions. One subagent owns one framework folder; folders share nothing writable, so they run fully in parallel.

**Tech Stack:** Rust 1.99.1 as the baseline toolchain (individual frameworks may pin their own), egui 0.38, Iced 0.14, Slint 1.19, GPUI 0.3 + GPUI Kit, Freya 0.5, Rune dev pin, Dioxus Native 0.8-alpha, Xilem/Masonry 0.5, Makepad 2.0, Vizia 0.4, Ribir 0.4-alpha, zgui 0.1, Floem git pin.

**Spec:** This document plus `rust-ui-showcase/SPEC.md` (created in Task 0). The old Phoenix frontend is *not* the reference here - the shared spec is.

## Global Constraints

- New work only under `rust-ui-showcase/`. Never edit `frontend/`, `rust-frontend/`, `crates/`, `config/` or any existing file.
- One page, one spec: every framework renders the same content in the same order with the same interactions. No framework gets a different page.
- All content, colors, sizes and data come from `shared/`. No framework app hardcodes its own copy.
- Each framework folder is its own Cargo workspace (frameworks have incompatible dependency graphs).
- Each subagent owns exactly one framework folder and never writes outside it.
- A framework that cannot build or run on Windows must report `BLOCKED` with the exact error - never a fake screenshot or a silently simplified page.
- No commits unless the operator authorizes them.
- Short space-free `CARGO_TARGET_DIR` per framework (e.g. `C:\showcase-egui`), `-j 1` per Cargo command.

## The Page (single spec, rendered by every framework)

Working title: **Phoenix Control Room**. Window 1400x900 at 100% DPI, dark theme.

Layout:

1. **Top bar** - product mark, breadcrumb `Projects / Phoenix`, search field, connection pill, avatar.
2. **Left rail** - 5 items with badges: Chat (3), Agents (12), Runs (148), Projects, Settings.
3. **Tabs** - Overview / Runs / Settings.
4. **Metric cards** - 4 cards: Active agents 12 (+3), Runs today 148 (+12%), Success rate 96.4% (-0.8), p95 latency 412 ms (+24).
5. **Agent table** - 8 rows, columns Name / Status / Model / Runs / Success / Latency, sortable by Name and Runs, filterable by the search field, row selection.
6. **Run form** - display name, model select (3), temperature slider (0.0-1.0), streaming checkbox, max tokens numeric, mode radio (Balanced/Fast/Precise), Create run button.
7. **Runs chart** - 12-point line chart from the shared data.
8. **Markdown card** - heading, bold, list, fenced code block, inline code.
9. **Project tree** - 2 projects, 4 threads, collapsible.
10. **Agent chat pane** - 3 static messages, one streaming assistant reply, one tool-call card with arguments and result.
11. **Modal** - opened by "New run": name input, Create/Cancel. Create pushes a toast.
12. **Status bar** - connection state, framework name and version, frame time.

Required interactions (each app records pass/fail in its report): tab switch, table sort, table search filter, row select, modal open/close, create -> toast, send message -> streamed reply, tree collapse.

## File Structure

```
rust-ui-showcase/
├── README.md                 # how to run everything + generated comparison index
├── SPEC.md                   # the page specification above, expanded
├── shared/
│   ├── content.toml          # every label, heading, message and option
│   ├── data.json             # deterministic agents, runs, chart points, tree
│   ├── palette.toml          # the exact colors used by every framework
│   └── capture-window.ps1     # window screenshot fallback for any framework
├── egui/
│   ├── Cargo.toml
│   ├── src/main.rs
│   ├── screenshots/
│   └── REPORT.md
├── iced/
├── slint/
├── gpui/
├── freya/
├── rune/
├── dioxus-native/
├── xilem/
├── makepad/
├── vizia/
├── ribir/
├── zgui/
└── floem/
```

Each framework folder is self-contained: `Cargo.toml` (own `[workspace]`), `src/`, `screenshots/`, `REPORT.md`.

## Framework Waves and Viability

Wave 1 - viable now:

| Folder | Framework | Version | Notes |
|---|---|---|---|
| `egui/` | egui + eframe | 0.38 | Reference implementation; easiest. |
| `iced/` | Iced | 0.14 | Widget ecosystem thinner; custom widgets expected. |
| `slint/` | Slint | 1.19 | `.slint` DSL + Rust logic. |
| `gpui/` | GPUI + GPUI Kit | 0.3 / kit 1.0 | May need nightly; 75+ components. |
| `freya/` | Freya | 0.5 | Skia; own reactive core. |
| `rune/` | Rune | dev pin | Own stack; headless `--snap`. |

Wave 2 - experimental, may block:

| Folder | Framework | Version | Known constraint |
|---|---|---|---|
| `dioxus-native/` | Dioxus Native | 0.8 alpha | Blitz HTML/CSS renderer, experimental. |
| `xilem/` | Xilem/Masonry | 0.5 | MSRV 1.100 - needs its own toolchain file. |
| `makepad/` | Makepad | 2.0 | Shader DSL, steep learning curve. |
| `vizia/` | Vizia | 0.4 | Small community. |
| `ribir/` | Ribir | 0.4 alpha | Alpha for two years. |
| `zgui/` | zgui | 0.1 | Very new. |
| `floem/` | Floem | git pin | Stale crates.io release; may not build. |

Excluded with a written reason in the README: Tauri/Dioxus-webview/Leptos (web UI in a webview, not native Rust UI), Bevy UI (game engine UI), and frameworks marked abandoned.

## Task 0: Shared spec and assets (controller, before dispatch)

**Files:** create `rust-ui-showcase/SPEC.md`, `shared/content.toml`, `shared/data.json`, `shared/palette.toml`, `shared/capture-window.ps1`, `README.md`.

- [ ] Expand the page spec into exact text, ordering, sizes and states.
- [ ] Write `content.toml` with every user-visible string keyed by section.
- [ ] Generate `data.json` deterministically (8 agents, 12 chart points, 2 projects / 4 threads, 3 chat messages + 1 streaming reply + 1 tool call).
- [ ] Write `palette.toml` with named colors (background, surface, text, muted, accent, success, warning, danger, border) - the same values the Phoenix dark theme uses where sensible.
- [ ] Write `capture-window.ps1`: given a process name and output path, bring the window to the foreground and capture its client area to PNG at 100% DPI.
- [ ] Verify the assets parse (`toml`/`json` via a quick Python or PowerShell check).

## Task N: One framework app (dispatched once per framework)

**Files:** everything under `rust-ui-showcase/<framework>/` only.

**Interfaces (all apps):**
- Read `../shared/content.toml`, `../shared/data.json`, `../shared/palette.toml` (runtime path resolved from the executable or `CARGO_MANIFEST_DIR`, or embedded with `include_str!`).
- Launch a 1400x900 window titled from `content.toml`.
- Optionally support `--screenshot <path>` when the framework can render headlessly.
- Write `REPORT.md`.

Steps per framework subagent:

- [ ] Read `SPEC.md` and `shared/*` fully.
- [ ] Create the Cargo project with the framework's latest version, pinned exactly, own `[workspace]`.
- [ ] Implement the page: layout, all 12 regions, shared data and palette.
- [ ] Implement the 8 required interactions.
- [ ] Build, run, and capture at least one screenshot: the framework's headless capture if available, else `shared/capture-window.ps1`, else document why neither works.
- [ ] Measure and record: framework version, clean build time, binary size (stripped), startup time to first frame, idle CPU after 5 s, Rust LOC (and DSL lines), dependency count.
- [ ] Record the interaction checklist with pass/fail.
- [ ] Record accessibility and agent tooling: AccessKit tree present? headless render? MCP? snapshot testing?
- [ ] Write `REPORT.md`: status `OK` / `PARTIAL` / `BLOCKED`, screenshot paths, metrics table, friction notes (API pain, docs, compile issues), and for `BLOCKED` the exact error and everything tried.
- [ ] Run the framework folder's own `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo build` where the framework permits.
- [ ] Report back with at most 5 lines.

## Task F: Integration and comparison index (controller)

- [ ] Verify every framework folder exists and has a `REPORT.md`.
- [ ] Confirm each `OK` report has a screenshot that opens and is 1400x900 (or the documented size).
- [ ] Generate the comparison table in `README.md`: framework, version, status, build time, binary size, startup, LOC, interactions passed, a11y, agent tooling, screenshot link.
- [ ] Rank frameworks by visual completeness first, then interaction completeness, then speed/size.
- [ ] Summarize the 3 best-looking and the 3 easiest-to-build, with evidence.

## Parallel Dispatch Rules

- One subagent per framework folder, all dispatched in one response once Task 0 is done.
- Each subagent owns its folder exclusively; shared files are read-only to them.
- Wave 1 first (6 agents). Wave 2 dispatched after Wave 1 reports, or immediately if the operator asks for maximum parallelism.
- Each framework gets its own target dir to avoid Cargo lock serialization: `C:\showcase-<framework>`.
- No subagent dispatches its own subagents.

## Acceptance Criteria

1. `README.md` lists every framework with an honest status.
2. Every framework folder contains a runnable project or a `BLOCKED` report with the exact error.
3. Every `OK`/`PARTIAL` folder has at least one screenshot of the same page.
4. The same content strings and data appear in every screenshot (spot-checked by the final reviewer).
5. Metrics are recorded per framework and compiled into the index.
6. Nothing outside `rust-ui-showcase/` was modified.

## Risks

- **Framework viability:** several wave-2 frameworks are alpha or stale; expected outcome is 8-11 working apps, not 13. Honest `BLOCKED` reports are the correct result.
- **Toolchains:** Xilem needs Rust 1.100 and GPUI may want nightly; each folder pins its own `rust-toolchain.toml`. This does not affect Phoenix's 1.99.1 pin.
- **Disk:** 13 dependency trees can consume tens of GB. Free space is checked before dispatch; target dirs are pruned after screenshots are captured.
- **Visual drift:** fonts and DPI differ. Every app fixes 100% scale, uses the same font family where available, and the spec pins exact sizes.
- **Time:** each app is a real implementation (roughly 300-900 lines). Wave 1 is the useful comparison; wave 2 is bonus.

## Execution Handoff

Plan saved to `docs/superpowers/plans/2026-12-18-rust-ui-showcase.md`. On approval I create `rust-ui-showcase/`, finish Task 0, and dispatch one subagent per framework folder.
