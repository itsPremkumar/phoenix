# Lightweight-dependency swaps — design + audit record

> **Point-in-time document (2026-11-30).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-11-30
Scope: repository-wide audit of heavy-weight components that have a lighter replacement,
followed by a deliberately small, verified implementation pass.

## Intent and why

A full audit of the workspace (170 `Cargo.toml` files, 110 unique external Rust crates,
`Cargo.lock`, frontend `package.json`, Docker/Tauri configs, and existing build docs such as
`BUILD_TIME_ANALYSIS.md`, `SURREALDB_ONLY_PLAN.md`, `KIRI_OPTION.md`) showed a number of
heavy components that can be replaced or removed. The goal is to (a) record that audit in
one place and (b) apply only the swaps that are both **strictly better** and **a few lines
of change**, so the result is reviewable and verifiable in one pass.

## Goals

- One document that lists the heavy → light findings with exact file:line evidence.
- Apply the four manifest-only swaps and document the already-scripted Kiri switch.
- Prove each change with a real gate (`cargo check`, `pnpm typecheck`, `pnpm test`), not by
  reading source. Report exact commands and results.
- Leave the repository in a state where no gate is weakened and no feature is silently
  dropped without being recorded here.

## Non-goals (this pass)

- Changing the database engine. `AGENTS.md` and `SURREALDB_ONLY_PLAN.md` forbid any other
  engine; `Cargo.lock` already contains zero `rusqlite`/`libsql`/`sqlx`/`redb`/`sled`/
  `rocksdb`/`mongodb`/`redis`. No change here.
- Feature-gating Boa / computer / multimodal by default. The consumers are not cfg-gated
  (`Cargo.toml:204-210`); turning the defaults off breaks the build. Recorded as a follow-up.
- Frontend rewrites (React Query hook, `marked` for markdown) and the Bun toolchain. These
  are real code/toolchain changes, not few-line edits. Recorded as follow-ups.
- Runtime behaviour changes. This pass only changes build-time dependency declarations.

## Anti-goals

- Removing Boa's `fuzz` feature: `javascript.rs:266` calls `.instructions_remaining()`, which
  requires it. Verified — must not be removed.
- Trimming `sysinfo`'s `network` feature: `phoenix-vitals/src/lib.rs` actively uses
  `sysinfo::Networks` (lines 215, 247, 360, 491-544). Verified — must not be removed.
- Re-enabling LTO or adding an embedded DB to "fix" a build problem.

## Constraints

- `AGENTS.md`: no embedded database engine; no weakening/deleting tests or gates; do not
  commit secrets or live operator config.
- Every change must be verified by the relevant gate before being called done.
- Keep the change set to manifest lines plus one document; no source rewrites.

## Approaches considered

1. **Safe pass (chosen)** — document the whole audit; implement only manifest-only swaps
   (#1-#4), document Kiri (#5). Lowest risk, fully verifiable with existing gates.
2. Everything now — also rewrite React Query/markdown and migrate to Bun. Much larger
   frontend test surface and higher regression risk; rejected for this pass.
3. Document only — rejected because the user asked to implement.

## The audit (heavy → light)

### Implemented in this pass

| # | Heavy thing | Lighter replacement | Evidence |
|---|---|---|---|
| 1 | `@radix-ui/react-dropdown-menu`, `@radix-ui/react-slot`, `@radix-ui/react-tooltip` | delete — **zero usages** in `frontend/src` | `frontend/package.json:28-30` |
| 2 | `reqwest` with `native-tls` | `rustls-tls` — removes `openssl`/`native-tls` from the graph; aligns with SurrealDB and `tokio-tungstenite`, already rustls | root `Cargo.toml:388`; `Cargo.lock` confirms both TLS stacks compiled |
| 3 | Dead `native-tls` feature declarations (nothing enables them) | delete | `phoenix-models/Cargo.toml:12,16`; `phoenix-model-providers:14`; `phoenix-context-management:11`; `phoenix-mcp:17` |
| 4 | `image` with 15 codecs incl. `jpeg_rayon` | `png` + `jpeg` only | `phoenix-mcp/Cargo.toml:52`; code only does `load_from_memory` + PNG write at `src/servers/computercontroller/docx_tool.rs:385-388` |
| 5 | Docker Desktop (VM engine) | **Kiri** — one command, already scripted; no Dockerfile/Compose change | `docs/KIRI_OPTION.md`, `scripts/container-engine.ps1` |

### Recorded, not implemented (larger changes)

- `boa_engine` (56.7 MB rlib) → `rquickjs`/`rhai`: needs cfg-gating the default-on features first.
- `iroh`/`iroh-relay` and `nostr`/`nostr-sdk` → lighter transport / removal of dormant features.
- `rmcp` ×6 crates → hand-written JSON-RPC 2.0; `agent-client-protocol` → local structs.
- `lopdf`/`docx-rs`/`umya-spreadsheet` behind `computer-controller` → trimmed codecs.
- `include_dir` ×4 → runtime file read; `keyring` 5 backends → env/encrypted config (security trade-off).
- `cap-std` → `std::fs` (security trade-off); `mdns-sd` → static peers; `portable-pty` → pipes.
- `fancy-regex` → `regex`; `chrono-tz` in 9 crates → fixed offset.
- Frontend: Tauri shell → plain served SPA; pnpm/Node → Bun; `react-markdown`+`remark-gfm` → `marked`; React Query → small hook; Playwright → `node:test`+`happy-dom`.
- Build: check in precompressed `canonical_models.json.zst`; load locales at runtime; `aws-lc-sys` prebuilt bindings.

### Rejected with evidence

- Other embedded databases — policy conflict (`AGENTS.md`, `SURREALDB_ONLY_PLAN.md`).
- `ureq`/`lexopt`/`miniserde` swaps — `BUILD_SPEED_MASTER_PLAN.md` §7: churn ≫ win.
- Removing Boa `fuzz` — breaks `.instructions_remaining()` (`javascript.rs:266`).
- Trimming `sysinfo` network — actively used.

## Implementation detail

1. `frontend/package.json`: remove the three `@radix-ui/*` entries; regenerate
   `frontend/pnpm-lock.yaml` with `pnpm install --lockfile-only` if the tool is available.
   Do not hand-edit the lockfile.
2. Root `Cargo.toml:388`: `features = ["json", "stream", "gzip", "rustls-tls"]`.
3. Delete the four dead `native-tls` feature lines; in `phoenix-models` also remove the
   now-unreferenced `pem`, `pkcs8`, `sec1` dependency declarations if they are used only
   by that feature (verify with `cargo machete`-style grep before deleting).
4. `phoenix-mcp/Cargo.toml:52`: `features = ["png", "jpeg"]`.
5. Document the Kiri command in the audit doc (no script changes needed).

## Verification gates

- `cargo check -p phoenix-cli -j 1 --keep-going` (one invocation covers all Rust manifest changes).
- `pnpm --dir frontend typecheck` and `pnpm --dir frontend test` (frontend manifest change).
- `cargo tree -i native-tls` / `cargo tree -i openssl` after the TLS flip to confirm they are gone
  from the default graph, or record honestly if another dependency still pulls them in.
- Report exact command + result for each; do not claim success from source reading alone.

## Follow-ups left to the builder

None for the chosen scope, apart from the documented larger items above. Any of them needs a
new design/plan round before implementation.
