# Frontend Stack Assessment (researched 2026-12-19)

Question answered: for each tool requested, is it already implemented here,
what is the latest version, and should it be added - and if so, where.

Legend: **KEEP** already in use and correct · **UPGRADE** in use but old ·
**ADD** recommended · **EVALUATE** only if a concrete need appears · **SKIP** do
not add now (reason given).

## The stack as it actually is today

| Item | In repo | Version installed | Latest (researched) | Verdict |
|---|---|---|---|---|
| Bun (package manager) | yes | 1.5.0 pinned | 1.5.x | KEEP |
| Vite | yes | 8.4.4 | 8.4.x | KEEP |
| Rolldown (bundler) | yes, via Vite 8 | bundled | bundled | KEEP |
| Oxc (transform/minify) | yes, via Vite 8 + Oxlint | bundled | bundled | KEEP |
| Oxlint | yes | 1.98.0 | 1.9x | KEEP |
| Oxfmt (formatter) | no | - | 0.83.0 (2026-12-14) | SKIP (still 0.x beta; Biome formats) |
| Biome | yes | 2.6.11 | 2.6.x | KEEP |
| React Compiler | yes (native Oxc) | oxc-transform-react 0.156 | bundled with plugin-react 6 | KEEP (budget ratified) |
| TanStack Virtual | yes | 3.15.4 | 3.15.x | KEEP |
| TanStack Query | no | - | 5.108.x | EVALUATE (big migration, no driver yet) |
| Zustand | no | - | 5.x | EVALUATE for ChatView state split |
| Tailwind CSS | yes | 4.3.5 | 4.3.x | KEEP |
| Lightning CSS | indirect (Tailwind optimize) | bundled | 1.x | ADD explicit for `cssMinify` |
| shadcn/ui | no | - | CLI-based | SKIP scaffold; REVIEW for overlays |
| Radix UI | no | - | Primitives 1.x | EVALUATE for overlays only |
| Lucide React | yes | 0.475.0 | 1.91.0 | UPGRADE (with test gate) |
| Tauri | yes (shell) | tauri 2.12.5 / CLI 2.12.4 | 2.12.x | KEEP |
| Tauri Channels | no | - | part of Tauri 2 | SKIP (no IPC in the UI today) |
| tauri-specta | no | - | 2.0.0-rc.28 | SKIP (no IPC surface yet) |

## Per-item detail

### Already implemented - keep
- **Bun** - package manager, script runner and test host (`packageManager:
  bun@1.5.0`), pinned in `frontend/package.json` and `config/versions.json`.
  The production build script invokes Vite through Node directly: on this
  Windows host `%TEMP%` writes are denied to the process the `bun run` script
  shim spawns (workbox then fails with EPERM), while `bunx vite build` and
  `bun node_modules/vite/bin/vite.js build` succeed on Bun 1.5. Node is a
  declared engine requirement and Vite's supported runtime, so the explicit
  form is the deterministic one; Node also runs the `node:test` suites.
- **Vite 8 + Rolldown + Oxc** - `vite@^8` in `frontend/package.json`;
  `manualChunks` was already converted to `advancedChunks` in `vite.config.ts`
  because Rolldown silently ignores the old key. Oxc is Vite 8's transformer and
  minifier; no separate install exists or is needed.
- **Oxlint** - `.oxlintrc.json` at repo root, `lint:fast` script, pre-commit hook.
- **Biome** - `frontend/biome.json`, formatter + linter, ratcheted rules.
  Oxfmt is still 0.x (0.83.0); replacing a stable formatter with a beta buys
  nothing that is measured here. Revisit at Oxfmt 1.0.
- **Tailwind CSS 4** - via `@tailwindcss/vite`; `@config` keeps the legacy JS
  theme. Lightning CSS is already what Tailwind uses to vendor-prefix, lower
  modern syntax and minify; `postcss.config.cjs` is deleted on purpose.
- **TanStack Virtual** - installed this wave; used in the four longest lists
  (transcript, thread sidebar, inbox, subagent list) by the FE-VIRTUALIZE case.
- **React Compiler** - `oxc-transform-react` 0.156 (the Rust port, peer-pinned to
  plugin-react 6.3's `>=0.152.0 <0.157.0` range) with `react({ compiler: ... })`
  in `vite.config.ts`. This is the supported Vite 8 path; the Babel preset route
  needs `@rolldown/plugin-babel` and measured 32-49 s builds versus 7.8 s here.
  Measured cost, accepted by the operator on 2026-12-19: total JS
  3844.4 KiB / gzip 1134.3 KiB (the budget is the ratchet record). The compiler
  still skips components carrying rule-suppression comments (17 sites in 10
  files at this revision, tracked in the hooks backlog) and code using
  try/finally (a Rust-port TODO).

### Upgrade
**Lucide React 0.475.0 -> 1.91.0** (`frontend/package.json`).
- It is the icon source behind the 88.5 KiB icons chunk. The 0.x -> 1.x line
  renamed/removed some icons, so the upgrade must be gated by
  `bun run typecheck` (missing exports fail loudly) plus `bun run test`.
- Correct place: dependency bump only; no code move.

### Add
**Lightning CSS (explicit)** - `bun add -d lightningcss`, then in
`vite.config.ts` `build.cssMinify: "lightningcss"`.
- Why: Tailwind v4 already runs Lightning CSS internally, but Vite's own CSS
  pipeline minifies with its default unless told otherwise; naming the minifier
  keeps one CSS optimizer instead of two behaviours. Verify the CSS byte delta.

### Evaluate only with a concrete driver (do not add speculatively)
- **Zustand 5** - the reason it exists here would be the ChatView state blob
  (~100 useState in one owner). If the ChatView split (FE-CHATVIEW-SPLIT) still
  leaves a giant shared state, a small store for the cross-cutting selection
  (`view`, `activeThreadId`, `inspectorTab`) is the first candidate. v5 gotchas:
  selectors returning new references need `useShallow`. Location if adopted:
  `frontend/src/lib/stores/*.ts`, never for server data.
- **TanStack Query 5** - the app already has a deliberate read contract
  (`lib/api.ts`, `useAsyncRead`, envelope coercers, honest error states) with
  tests pinning its honesty semantics. Query would replace that contract
  wholesale - a large migration with no present pain driver. Revisit only for a
  new data-heavy surface (e.g. if caching/invalidations start duplicating).
  Rule from the research: server state -> Query, client state -> Zustand, small
  subtree values -> Context.
- **Radix UI / Base UI for overlays** - the repo has hand-rolled primitives
  (`components/primitives/`, `ui.tsx`) with an a11y warning backlog (dialog,
  menu, listbox). shadcn/ui itself is a copy-in pattern, not a dependency, and
  now defaults to Base UI (since July 2026; Radix still fully supported). Do NOT
  scaffold shadcn; DO evaluate adopting Radix/Base UI primitives one overlay at
  a time where the backlog shows real defects (focus trap, typeahead,
  aria-activedescendant). Correct place: `components/primitives/overlays/`.

### Skip now
- **Tauri Channels** - Channels are for ordered high-throughput Rust -> JS
  streaming. The UI today talks HTTP/SSE to `phoenix-api`; `@tauri-apps/api`
  has zero import sites in `frontend/src`. Add only if a Tauri command needs to
  stream (e.g. updater progress).
- **tauri-specta** - generates typed TS bindings for Tauri commands/events. With
  no IPC surface in the UI there is nothing to type yet; adopt when commands
  multiply (it also types events and `Channel<T>`).

## Correct locations summary

| Concern | Location |
|---|---|
| Toolchain pins | `frontend/package.json`, `frontend/bun.lock` |
| Build/bundling/chunks | `frontend/vite.config.ts` |
| Lint split | `frontend/biome.json` (format+lint), `.oxlintrc.json` (deep lint) |
| Version pins for the product | `config/versions.json` (bun), `rust-toolchain.toml` (rust) |
| Global client state (if Zustand) | `frontend/src/lib/stores/` |
| Server state (if Query) | would replace `frontend/src/lib/api*.ts` read contract - big decision |
| Overlay primitives (if Radix/Base UI) | `frontend/src/components/primitives/overlays/` |
| Tauri IPC bindings (if specta) | `frontend/src-tauri/` + generated `frontend/src/lib/tauri-bindings.ts` |

## Executed in this wave
- TanStack Virtual, React Compiler (native Oxc path), bundle visualizer and PWA
  plugin installed; virtualizer + compiler + PWA wired by the running agents.
- Explicit Lightning CSS minify: `build.cssMinify: "lightningcss"` in
  `vite.config.ts`.
- Lucide upgrade 0.475 -> 1.94 with the ESM entry resolved from the package
  manifest in tests/support/lucide-entry.mjs instead of a pinned dist path.
- Bundle budget ratified at 3844.4 KiB JS / 148.5 KiB CSS after the compiler
  decision above (recorded with `check:bundle --write`, reviewed in the commit).
