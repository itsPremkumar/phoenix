# Phoenix Agentic UI/UX Verification and Bug-Fix Playbook

Status: research record, not an approved plan.
Date: 2026-12-18.
Companions: `PHOENIX_RUST_FRONTEND_FRAMEWORK_EVALUATION.md` (framework decision), `PHOENIX_EGUI_ECOSYSTEM_RESEARCH.md` (egui crates and tooling).
Scope: how an AI agent can verify, diagnose and fix UI/UX defects in a pure-Rust native frontend, and which framework wins which scenario.

# Part A - Scenarios where Rune wins, and the best solution for each

| # | Scenario | Why Rune wins | Best solution | If you stay on egui |
|---|---|---|---|---|
| 1 | Startup / warm launch | 192 ms warm start (NitroUI benchmark, M3), 38.1 ms first paint in OpenCode Desktop on Windows (from 556 ms) | Keep the binary lean, prewarm GPU and shaders (`rune::prewarm_gpu`), avoid heavy first-frame work | Lazy-init panels, release unused textures, `request_repaint_after` when idle |
| 2 | Memory / idle cost | 79 MB in the 100k-row list run; ~22 MB hello window; 0% CPU at rest | Profile with `--profile perf`; keep CPU painter thread pools small | Virtualize, cache layouts, avoid per-frame clones |
| 3 | Animation / feel | Analytic springs with velocity-preserving retargets, per-edge layout animation, reduced-motion fallback | Use `Spring::new(duration, bounce)` and `motion::*` tokens; run `scripts/motion-audit` | `ctx.animate_*` + custom easing; animate only what changes |
| 4 | Headless agent verification | Deterministic virtual clock; `--snap`, `--tree`, `--script`, `--trace`, `--strip`, `--video`, `--html`; `App::headless_runtime`; `App::playground` | Make headless runs part of every change: snap + tree + script, then read them back | Replicate with `egui_kittest` snapshots plus a small `--snap/--tree` CLI |
| 5 | Hot reload | `rune dev` / `hot` via Subsecond | Run the app under `rune dev` while the agent edits | External `subsecond`/`hot-lib-reloader`, or fast incremental rebuilds |
| 6 | Deterministic CI | Virtual clock, deterministic text rasterizer (CoreGraphics port), fixed virtual time | Golden-test every screen/story in CI on a pinned rev | kittest is deterministic too; pin fonts/scale and disable motion |
| 7 | Design-system fit (OpenCode-style agent app) | `rune-kit` mirrors `@opencode/ui`; OpenCode theme included | Adopt `rune-kit` tokens and customize | Build a Phoenix theme crate and primitives |
| 8 | Architecture control | Own renderer, text engine, layout store, springs, Metal backend | Choose Rune only if you want to live with a fast-moving full stack | egui gives modularity and a huge ecosystem instead |
| 9 | Production proof for an AI agent app | OpenCode Desktop 2.6.0 ships on Rune on Windows | Treat Windows support as validated by a real product | egui is validated by Rerun |

Rune does **not** win on maturity, widget ecosystem, dependency hygiene (git pin + vendored forks), accessibility qualification, or human documentation. egui wins those.

# Part B - Complete agentic UI/UX automation, verification and bug-fix playbook

## 1. Observation layer (give the agent eyes)

1. Headless PNG render at fixed size, scale, theme and fonts.
2. Element tree dump (JSON) with roles, labels, values, bounds.
3. Accessibility tree dump (AccessKit) - the same tree a screen reader sees.
4. Paint command stream (what was drawn, where, in what color).
5. Motion trace per frame (timings, springs, layout deltas).
6. Video/filmstrip capture for animations.
7. Layout geometry report (rects, clipping regions, scroll offsets).
8. Pixel-to-source provenance (Rune's planned target: which file:line drew a pixel).

## 2. Interaction layer (give the agent hands)

9. Scripted input replay: clicks, typing, keys, drag, wheel, scroll, resize.
10. Semantic action dispatch through AccessKit (`click_accesskit`, `focus`, `scroll_to_me`) - deterministic, no coordinates.
11. Story/playground fixtures: one reproducible state per component (Rune `--playground`, fenestra JSON, egui demo states).
12. Live MCP driving of a running app (egui_mcp, iced-mcp, gpui-agent).
13. Record-and-replay flows (iced-mcp flows, Rune `--script` + `--video`).
14. Randomized action sequences (monkey testing) guided by the tree.
15. Viewport matrix: mobile/tablet/desktop sizes.
16. Theme matrix: light/dark/high contrast.
17. Locale matrix: long strings, RTL, CJK, emoji.
18. Scale matrix: 100%, 125%, 150%, 200% DPI.
19. Reduced-motion mode.
20. Keyboard-only traversal and focus-order checks.

## 3. Oracles (define "correct")

21. Semantic assertions by role/label/value (kittest `get_by_label`, `get_by_role`).
22. Golden screenshot pixel diff with a threshold and per-OS baselines.
23. Layout invariants: no overlapping interactive rects, no clipped text, nothing off-screen, no zero-size widgets.
24. Minimum tap/click target size (44 px on touch).
25. Text-overflow detection (ellipsis or wrap, never silent cut).
26. Duplicate element IDs.
27. Unnamed interactive controls (egui_kittest fails this automatically; iced-mcp audits it).
28. Contrast ratio checks.
29. Focus visibility and focus trap correctness.
30. Performance budgets: frame p50/p95, missed refreshes, memory, startup.
31. Determinism check: render twice, compare hashes.
32. State invariants after each action (data model consistency).
33. Console/log/error assertions.

## 4. Bug discovery (go beyond example tests)

34. Property-based UI testing: generate action sequences, assert invariants hold (Bombadil for web/TUI, proptest for logic, Kea2-style for mobile). 2026 research shows it finds non-crashing logic bugs that example tests miss.
35. Fuzzing: random events, resizes, rapid toggles, double-clicks during async loads - the classic race-condition bug ("tap twice before the first finishes").
36. Differential testing: same app across themes/scales/locales/backends; compare trees and pixels.
37. Mutation testing: inject small bugs (`<` -> `<=`, `-` -> `+`) and check the suite kills them. Evidence from 2026: 92% coverage with a 58% mutation score is common; AI-written tests often execute code without asserting results. Use `cargo-mutants` for Rust logic.
38. LLM-as-judge on screenshots - advisory only. Evidence: open-ended "is it wrong?" judges flag 18-82% of clean screens; written yes/no assertions per screen work better (0 false alarms vs 16/24 for a plain pixel diff in one experiment), and VLMs still miss 14-36% of one-property changes on full-page screenshots. Never use it as the only gate.
39. Visual critique with a fixed rubric (renders, nav, content visibility, readability, layout, spacing, images, targets, colors, hierarchy, overlap, overflow).
40. Trace analysis: slow frames, repaint storms, layout thrash, memory growth.
41. A11y audit: missing names/roles, broken keyboard paths.
42. Crash/panic capture with backtraces and error boundaries.

## 5. Fixing loop

43. Reproduce with a minimal fixture (seed, rev, size, theme).
44. Turn the reproduction into a failing automated test first.
45. Fix, rerun the same test, then a changed input to prove it generalizes.
46. Emit a failure bundle: tree + diagnostics + screenshot + diff + logs + trace.
47. Auto-bisect by seed or commit when the reproduction is flaky.
48. Use hot reload for fast iteration while fixing.
49. Keep a bug registry with stable IDs and link each fix to its test.
50. Require before/after screenshots and tree diffs in the fix report.

## 6. CI and regression gates

51. Deterministic environment: pinned fonts, fixed scale, virtual clock, reduced motion.
52. Per-OS golden baselines, reviewed by a human.
53. Flake detection: run critical flows N times.
54. Budget gates: frame time, memory, binary size, startup.
55. Mutation-score threshold on critical modules.
56. Forbid agents from approving their own visual baselines (`UPDATE_SNAPSHOTS` only in a reviewed commit).
57. Guard against test weakening (no deleted assertions, no `#[ignore]`, no threshold inflation).
58. Publish artifacts (HTML report, JUnit XML, diff images) for every run.

## 7. Best concrete solution per framework

| Framework | Observation | Interaction | Discovery | CI |
|---|---|---|---|---|
| **Rune** | `--snap`, `--tree`, `--trace`, `--video` | `--script`, `headless_runtime`, inspect socket | motion-audit, playground stories | pin a rev, add your own required CI (upstream has none on the pinned branch) |
| **egui** | `egui_kittest` snapshots, `egui_inspection` | `egui_mcp`, kittest actions | a11y-name check, alignment check, custom diagnose crate | kittest + `kittest.toml` thresholds |
| **Iced** | `iced_test` screenshots | `iced_test` simulator, iced-mcp | iced-mcp `diagnose`/`audit`, flows | `run-suite` with failure bundles |
| **GPUI** | `gpui-shot`, GPUI Kit baselines | `gpui-agent` MCP, `simulate_*` | `gpui-visual-test` English expectations | headless goldens on supported platforms |

## 8. What I recommend for Phoenix

1. Use Rune's harness ideas even if you choose egui: every change must produce a PNG, a tree dump, a scripted replay and (for motion) a trace.
2. Build `phoenix-ui-verify` with four gates: semantic (AccessKit queries), visual (goldens), a11y (names/roles/focus), and budget (frame/memory/startup).
3. Run property-based actions nightly; run mutation testing weekly on core UI logic.
4. Use an LLM judge only as an advisory critic with yes/no assertions, never as the merge gate.
5. If you adopt Rune, pin a `dev` rev, wrap it with your own CI gates, and start with the chat panel - its Windows production evidence is now real, but its API is still 0.0.1.

## 9. Sources

- https://github.com/anomalyco/rune - Rune UI framework
- https://entrpi.github.io/misc/rune-review/ - third-party Rune architecture review
- https://github.com/imranbarbhuiya/nitro-ui-desktop-bench - NitroUI macOS desktop benchmark (2026-12-10)
- https://github.com/anomalyco/rune/issues/204 - Rune 120 Hz scroll pacing issue
- https://github.com/anomalyco/rune/issues/8568 - Rune Windows CPU painter thread counts
- https://aibacon.net/posts/opencode-drops-electron-rune-rust-ui-dec-18.html - OpenCode Desktop 2.6.0 on Rune
- https://gpui-starter.freeoxide.com/blog/gpui-vs-rune/ - GPUI vs Rune analysis
- https://cpui.io/guides/performance - cross-framework CPU/memory measurements
- https://blog.zortax.de/posts/benchmarking-gui-frameworks - December 2026 GUI benchmark
- https://emilk.github.io/egui - egui
- https://docs.rs/egui_kittest - egui headless harness
- https://docs.rs/kittest - kittest queries
- https://accesskit.dev - AccessKit
- https://github.com/antithesishq/bombadil - property-based UI testing
- https://www.wakunguma.com/blog/ui-property-tests - property-based UI tests
- https://dl.acm.org/doi/10.1145/3803437.3806416 - Kea2 property-based mobile testing
- https://www.qabash.com/blog/mutation-testing-ai-written-tests - mutation testing for AI-generated tests
- https://tester.live/mutation-testing-ci-test-effectiveness - mutation testing in CI
- https://programmingtheloop.com/experiments/visual-checks - LLM judge vs pixel diff experiment (2026-11)
- https://arxiv.org/pdf/2611.35506 - A11yDetectBench browser-agent accessibility benchmark
- https://arxiv.org/html/2611.10234 - ScreenProof target-free UI fault finding
- https://github.com/microsoft/playwright-mcp - Playwright MCP
- https://argos-ci.com/blog/playwright-mcp-visual-testing - agent self-check vs CI visual regression
- https://argos-ci.com/blog/coding-agents-ui-verification - what an agent screenshot proves
- https://diffy.website/blog/visual-regression-testing-ai-coding-agents/ - visual checks agents can read
- https://github.com/MartinCastroAlvarez/ui-review-agent - deterministic layout/a11y/visual review agent
- https://developer.chrome.com/blog/p2er-ui-verification-with-devtools-for-agents - Chrome DevTools for agents
- https://github.com/allient/iced-mcp - iced-mcp diagnostics and flows
- https://github.com/wsp-labs/gpui-agent - GPUI agent MCP
- https://github.com/Ziinc/gpui-visual-test - GPUI visual tests
