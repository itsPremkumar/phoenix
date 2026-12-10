# Heavy → lightweight dependency audit

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-11-30; frontend tooling status updated 2026-12-05. Scope: all 170 `Cargo.toml` manifests, 110 unique external Rust crates,
`Cargo.lock`, frontend `package.json`, Docker/Tauri configs, and existing build docs
(`BUILD_TIME_ANALYSIS.md`, `SURREALDB_ONLY_PLAN.md`, `KIRI_OPTION.md`).

Design record: [lightweight-swaps-design.md](superpowers/specs/2026-11-30-lightweight-swaps-design.md)
Implementation plan: [2026-11-30-lightweight-swaps.md](superpowers/plans/2026-11-30-lightweight-swaps.md)

## Current state

- Frontend is **React 19 + Vite 6 + Bun 1.4.4**. Node 24 remains for the `node:test` suite. There is no Next.js; the framework half of the
  "Next.js → React + Bun" example is already done.
- Database is **SurrealDB 4.0.1 only**. `Cargo.lock` contains zero `rusqlite`, `libsql`,
  `sqlx`, `redb`, `sled`, `rocksdb`, `mongodb`, `redis`. The `embedded-db` feature
  (`kv-surrealkv`/`kv-mem`) is legacy and off by default.
- The three heavy tool subsystems (`code-mode`, `computer`, `multimodal`) are feature-gated but
  default-ON; turning them off needs cfg-gating host consumers first.

## Frontend

| Heavy thing | Lighter replacement | Evidence | Status |
|---|---|---|---|
| `@radix-ui/react-dropdown-menu`, `@radix-ui/react-slot`, `@radix-ui/react-tooltip` | delete — zero usages in `frontend/src` | `frontend/package.json:28-30` | **Implemented** |
| `@tanstack/react-query` | small local fetch/mutation hook | 3 files: `src/main.tsx:4`, `src/lib/queries/memory.ts:1`, `src/components/BrowserSessionGate.tsx:2` | Follow-up |
| `react-markdown` + `remark-gfm` | `marked` | 3 components: `ThinkingBlock.tsx:16-17`, `MessageItem.tsx:4-5`, `CodeBlock.tsx` (custom renderers) | Follow-up |
| `lucide-react` (131 usages) | inline SVG subset | high churn | Follow-up |
| `qrcode` + `jsqr` (8 + 2 usages) | single small codec | low value | Follow-up |
| Playwright 1.64 | `node:test` + `happy-dom` | `package.json:22,45,52` | Follow-up |
| Tailwind CSS 3 + PostCSS | vanilla CSS | large rewrite | Follow-up |
| pnpm package manager / frontend build commands | **Bun** | `frontend/package.json`, `frontend/bun.lock`, CI, setup scripts, Tauri and Dockerfiles | **Implemented**; Node 24 remains for `node:test` and repository QA scripts |
| Tauri 2.12 shell | plain served SPA (`phoenix-web` already serves `dist/`) | `frontend/src-tauri/Cargo.toml:24-25` | Follow-up |

## Backend / Rust dependencies

| Heavy thing | Lighter replacement | Evidence | Status |
|---|---|---|---|
| `reqwest` with `native-tls` | **`rustls-tls`** | root `Cargo.toml:388`; `Cargo.lock` had both TLS stacks | **Implemented** |
| Dead `native-tls` feature declarations | delete | `phoenix-models:12,16`, `phoenix-model-providers:14`, `phoenix-context-management:11`, `phoenix-mcp:17` | **Implemented** |
| `image` with 15 codecs + `jpeg_rayon` | **`png` + `jpeg` only** | `phoenix-mcp:52`; code only does `load_from_memory` + PNG write (`docx_tool.rs:385-388`) | **Implemented** |
| `boa_engine` 0.22 (56.7 MB rlib) | `rquickjs` / `rhai` | `Cargo.toml:372`, `phoenix-code-mode:11`; needs cfg-gating first | Follow-up |
| `iroh` + `iroh-relay` (QUIC/P2P) | lighter transport / drop dormant roaming | `phoenix-runtime:31-32` | Follow-up |
| `nostr` + `nostr-sdk` (nip44/nip59) | minimal signed-event HTTP | `phoenix-link:23-24` | Follow-up |
| `rmcp` 3 ×6 crates | hand-written JSON-RPC 2.0 | `provider-formats:13`, `provider-contracts:21`, `phoenix-models:52`, `model-providers:48`, `phoenix-mcp:40`, `context-management:19` | Follow-up |
| `lopdf` / `docx-rs` / `umya-spreadsheet` | trimmed codecs / `calamine` | `phoenix-mcp:19,50-53` (`computer-controller` feature) | Follow-up |
| `include_dir` 0.7 ×4 | runtime file read | `phoenix-models:44`, `model-providers:47`, `context-management:17`, `phoenix-mcp:48` | Follow-up |
| `keyring` 3.6 with 5 OS backends | env / encrypted config (security trade-off) | `phoenix-security:39-50` | Follow-up |
| `cap-std` + `cap-fs-ext` | `std::fs` + existing path jails (security trade-off) | `phoenix-security:15`, workspace `:374-375` | Follow-up |
| `sysinfo` with `network` | minimal features | `phoenix-vitals:19` — **network is actively used, do not trim** | Rejected |
| `mdns-sd` 0.21 | static peer config | `phoenix-api:105`, `parity-peer-ext:26`, workspace `:382` | Follow-up |
| `portable-pty` 0.9 | subprocess pipes | `phoenix-unified-exec:10`, workspace `:385` | Follow-up |
| `fancy-regex` 0.14 | workspace `regex` 1 | `phoenix-tui-code-preview:11`, `phoenix-agent-terminal-ui:19` | Follow-up |
| `chrono-tz` 0.10 ×9 | fixed offset / `tz-rs` | 5 storage repos, facade, surrealdb, scheduler, scheduler-cron | Follow-up |
| Two `reqwest` versions (0.12 + 0.13 alias) | one version | `phoenix-models:51`, `model-providers:49`; comment says modules were written against 0.13 | Follow-up |
| Vendored `swiftide-indexing` (51 files) | published crate / drop | `phoenix-graph-engine/vendor/` | Follow-up |
| `proptest`, `wiremock`, `pretty_assertions` | plain tests / `mockito` | dev-dependencies only | Follow-up |

## Database / storage

| Heavy thing | Lighter replacement | Evidence | Status |
|---|---|---|---|
| SurrealDB embedded engine (`kv-surrealkv`, `kv-mem`), 2 GB compile peaks | ws-only client + external server; `mem://` for ephemeral | `Cargo.toml:400`, `phoenix-storage-surrealdb:11`, `phoenix-cli:22` | Rejected as engine swap (policy); lean path already in place |
| `compat/store.rs`: 14,384 lines, 1,523 `async fn`, ~100 `Arc<dyn>`, 201.6 MB rlib | per-domain split (already applied) + remove 167 stubs | `STORE_RS_EXPLAINED.md`, `BUILD_SPEED_MASTER_PLAN.md` Tier 0 | Partially implemented |
| `phoenix-api/src/lib.rs`: 9,855 lines, 267.8 MB rlib, merged `Router<AppState>` | nested per-domain routers | `BUILD_TIME_ANALYSIS.md` §2 | Follow-up |
| Derive avalanche: `custom_requests.rs` 211 derives, `cli.rs` 160 | one macro / fewer `JsonSchema` derives | `BUILD_TIME_ANALYSIS.md` §4 | Follow-up |
| Multiple TLS stacks (`rustls` + `native-tls`/`openssl` + `webpki-roots`) | rustls only | root `Cargo.toml:388` | **Implemented** (workspace reqwest) |

## Containers / build / packaging

| Heavy thing | Lighter replacement | Evidence | Status |
|---|---|---|---|
| Docker Desktop (VM engine) | **Kiri** — drop-in Docker Engine API, same Dockerfile/Compose/CLI | `docs/KIRI_OPTION.md`, `scripts/container-engine.ps1` | **Documented** (operator switch below) |
| 3-stage build (`node:24-alpine` + `rust:1.99-bookworm` + `debian-slim`) | prebuilt binary + distroless runtime | `deploy/Dockerfile*` | Follow-up |
| `aws-lc-sys` C build (~9 min stall) | `prebuilt` bindings | `BUILD_SPEED_MASTER_PLAN.md` E9 | Follow-up |
| zstd-19 compression of 5.6 MB model catalog in `build.rs` | checked-in `.zst` | `BUILD_SPEED_MASTER_PLAN.md` E8 | Follow-up |
| Localization `build.rs` generating `i18n_data.rs` from 3.2 MB locales | runtime loading | `BUILD_TIME_ANALYSIS.md` §7 | Follow-up |
| Thin LTO (4 h link) | `lto = false` | `Cargo.toml:427` | Already applied |

## Kiri switch (operator action, read-only verification done)

Docker Desktop stays installed and remains the default. Kiri is an additional engine; only the
CLI context changes. The script was verified with `./scripts/container-engine.ps1 status`
(both contexts, `desktop-linux` and `kiri`, are listed). To opt in:

```powershell
./scripts/container-engine.ps1 use -Engine kiri
./scripts/container-engine.ps1 doctor -Engine kiri
./scripts/container-engine.ps1 build -Engine kiri
./scripts/container-engine.ps1 up -Engine kiri
./scripts/container-engine.ps1 use -Engine docker   # switch back
```

Do not run `use -Engine kiri` as part of an automated change — switching the machine's active
container engine is an operator decision. Full details: `docs/KIRI_OPTION.md`.

## Rejected with evidence

- **Another embedded database** — conflicts with `AGENTS.md` and `SURREALDB_ONLY_PLAN.md`.
- **`ureq`/`lexopt`/`miniserde`** for `reqwest`/`clap`/`serde` — `BUILD_SPEED_MASTER_PLAN.md` §7:
  churn ≫ win.
- **Removing Boa's `fuzz` feature** — `phoenix-code-mode/src/javascript.rs:266` calls
  `.instructions_remaining()`; verified it breaks the build.
- **Trimming `sysinfo` `network`** — `phoenix-vitals/src/lib.rs:215,247,360,491-544` uses it.
- **Turning off code-mode/computer/multimodal defaults** — host consumers are not cfg-gated
  (`Cargo.toml:204-210`).

## Verification of this change set

- Bun migration: `bun install --frozen-lockfile`, `bun run typecheck`, `bun run build`, and `bun run verify` exit 0; 3,280 Node-based frontend tests pass.
- Lockfile: `frontend/bun.lock` was generated from the existing pnpm lockfile; pnpm lock/config files were removed after the frozen Bun install passed.
- Route coverage: `bun run coverage:phoenix --json` matches the Node output; its path calculation is corrected and the package script now runs Bun.
- TLS before: `cargo tree -i native-tls -p phoenix-cli` showed `native-tls v0.2.18` via
  `hyper-tls v0.6.0` → `reqwest v0.12.28`.
- TLS after: `cargo tree -i native-tls -p phoenix-cli` and `-i openssl -p phoenix-cli` both
  report "package ID specification did not match any packages" — removed from the graph.
- Full Rust gate `cargo check -p phoenix-cli -j 1 --keep-going` exit 101, caused by a
  **pre-existing defect at HEAD**, not by this change:
  `crates/plugins/agents/phoenix-ai-providers/src/stream.rs:99,125` use
  `ProviderError::ContextLengthExceeded`, but the enum in
  `phoenix-ai-utils/src/utils_inner/stream_failure.rs:308` has no such variant. This file was
  not edited by this change; the gate was not weakened and the defect is left for its owner.
  The narrower gate on the changed crates that do not depend on that broken crate
  (`cargo check -p phoenix-mcp -p phoenix-context-management -j 1 --keep-going`) is the
  applicable verification for the manifest edits.
