# Cleanup and separation audit

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06. Status: **AUDIT ONLY - no cargo command was run and no source file was
edited for this document.** Evidence is file reads, `git` queries and read-only scans over
the working tree (throwaway Node/PowerShell scans kept outside the repository, in
`%TEMP%\opencode`).

Inputs read first:

- `docs/superpowers/plans/2026-12-06-dev-production-separation.md` (`58528da3`)
- `docs/consolidation/DUPLICATION-REGISTER.md`
- `docs/consolidation/audits/runtime-config-data-layer.md` (`844ce498`)
- `docs/consolidation/audits/duplication-reaudit-2026-12-06.md` (`423783d6`)
- `docs/consolidation/audits/pa10-feature-gating-inventory.md` (in-flight, untracked at
  read time)

Tree state: `HEAD = 58528da3` plus unrelated uncommitted changes made concurrently by
another session (`crates/platform/storage/phoenix-storage-live/src/live_hub.rs`,
`crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs`). They were not
touched. Because the tree was changing while this audit ran, every claim below is pinned
to a path and the line content read at audit time.

Stale-lock check (the usual rule): `Cargo.lock` contains every workspace package except
`phoenix-workflow` (excluded from the workspace on purpose, `Cargo.toml:13`), so the lock
is not stale. No repository `phoenix.surrealdb` data directory and no stale `LOCK` file
exist today; `%APPDATA%\phoenix\surreal-data` was not touched and must not be touched.

## Summary counts

| Area | Actionable findings | Verified clean / negative | Highest severity |
|---|---:|---:|---|
| 1. Unwanted compilation | 4 | 3 | High (feature gating is a no-op) |
| 2. Dev-vs-production leakage | 6 | 2 | High (Docker context has no ignore file) |
| 3. Repo hygiene | 5 | 2 | Medium (tracked binaries, dead crates) |
| 4. Separation gaps | 4 | 1 | High (duplicate parity API compiled into the server) |
| 5. Duplication leftovers | 5 | (Rust clusters deferred to the re-audit) | Low |
| **Total** | **24** | **8** | |

Severity: **H** = can change the shipped artifact, its contents or its build;
**M** = meaningful waste or latent failure; **L** = hygiene/documentation.

---

## 1. Unwanted compilation

### 1.1 Classification of the named subsystems

`Cargo.lock` is feature-independent: it pins every package any feature *could* enable,
so lock presence is **not** evidence of compilation. The table therefore separates what
the lock resolves from what the manifests actually enable.

Lock closures below are name-based upper bounds over `Cargo.lock` (they include shared
dependencies such as `serde`/`tokio` and both `lopdf` versions). Total lock: 1,217
package entries, 1,063 unique names.

| Subsystem | Lock closure | Compiled today? | Enablement chain (manifest evidence) |
|---|---:|---|---|
| code-mode / Boa | 119 pkgs (33 exclusive) | **Yes** | `phoenix-tools/Cargo.toml:13` default includes `code-mode`; `phoenix-cli/Cargo.toml:34` default forwards it; `phoenix-host-composition/Cargo.toml:12` default forwards it. |
| computer | small (core/serde/tokio only) | **Yes** | Same three defaults (`phoenix-tools:13`, `phoenix-cli:34`, `host-composition:12`); `phoenix-multimodal`/`phoenix-computer` have no heavy native deps. |
| multimodal | small (reqwest-based) | **Yes** | Same defaults; `phoenix-multimodal/Cargo.toml` pulls only core/plugin-sdk/models/voice/browser/reqwest. |
| tree-sitter + 6 grammars | 23 pkgs | **Yes** | Root sets `phoenix-codegraph = { default-features = false }` (`Cargo.toml:256`) but `phoenix-graph-engine/Cargo.toml:12-13` has `default = ["tree-sitter"]` → `phoenix-codegraph/tree-sitter`; graph-engine is a default dependency of CLI (`phoenix-cli/Cargo.toml:97`), tools (`:24`), host-composition (`:37`) and api (`:102`). |
| xlsx read (calamine) | 56 pkgs | **Yes** | `phoenix-documents/Cargo.toml:24-27` non-optional; `phoenix-tools/Cargo.toml:27` depends on documents. |
| xlsx write (rust_xlsxwriter) | 1 pkg | **Yes** | `phoenix-documents/Cargo.toml:13-14` `default = ["xlsx"]`; no consumer opts out. |
| pdf (pdf-extract → lopdf 0.42) | 16 pkgs | **Yes** | `phoenix-documents/Cargo.toml:37-39` non-optional. |
| MCP document tools (umya, docx-rs, image, lopdf 0.45) | 65 / 24 / 24 pkgs | **No** | `phoenix-mcp/Cargo.toml:13` `default = []`; `computer-controller` (`:18`) is enabled nowhere. Lock-only. |
| peer / iroh | 260 pkgs | **No** | Root opts out (`Cargo.toml:318` `default-features = false`); no manifest names `features = ["peer"]`. Lock-only. |

### Findings

| ID | Finding | Evidence | Class | Severity | Recommended action |
|---|---|---|---|---|---|
| CS-01 | **The CLI feature flags are a no-op for code-mode.** Even `cargo build -p phoenix-cli --no-default-features` still compiles Boa, because `phoenix-tools` is depended on with its own defaults by other crates in the same graph. Resolver 2 unifies features across all normal dependents. | `phoenix-cli/Cargo.toml:34-37`; `phoenix-tools/Cargo.toml:13`; `phoenix-api/Cargo.toml:73`; `phoenix-host-composition/Cargo.toml:62`; `phoenix-agent/Cargo.toml:24`; `phoenix-harness/Cargo.toml:17`; `phoenix-evolution/Cargo.toml:19`; `phoenix-orchestrator/Cargo.toml:34`; root workspace dep `Cargo.toml:297` has no `default-features = false`. `phoenix-code-mode` is also a workspace member (`Cargo.toml:92`), so `cargo build --workspace` compiles it regardless. Boa is the largest single unit in the release profile comment (`Cargo.toml:457`, 14.6 min). | feature unification / build graph | **H** | Add `default-features = false` to the `phoenix-tools` workspace entry and to every consumer that does not need a subsystem, then gate the remaining source (PA-10 inventory: 13 unguarded items). Build the server with `-p phoenix-cli --no-default-features --features <server set>`, never `--workspace`. |
| CS-02 | **computer and multimodal are equally forced on**, and their host surfaces are unguarded. | Same manifests; `phoenix-host-composition/src/lib.rs` registers the computer family unconditionally (PA-10 inventory rows); `phoenix-api/src/routes/integrations/multimodal_voice.rs:14` uses `phoenix_tools::wake_word`; `phoenix-api-parity-rest/src/office.rs:816,845,907` uses `vision, ocr, audio`; `phoenix-api-execution/src/execution/operator.rs:10` uses `computer`. | feature unification + ungated source | **H** | Same as CS-01; gate host-composition bundles, handlers and the API call sites behind the same features (PA-10 order). |
| CS-03 | **tree-sitter is compiled even though the workspace opted out.** The root opt-out is undone by graph-engine's default feature. | `Cargo.toml:256`; `phoenix-graph-engine/Cargo.toml:12-13`; `phoenix-codegraph/Cargo.toml:13-21`. | feature unification | **M** | Set `default-features = false` on the `phoenix-graph-engine` workspace entry too, or invert the default so only explicit consumers enable the code-graph index. |
| CS-04 | **Document parsing is not feature-scoped.** PDF extraction and spreadsheet reading cannot be dropped from a server that never handles documents; xlsx generation is only a default away. | `phoenix-documents/Cargo.toml:13-14,24-27,37-39`; sole consumer `phoenix-tools/Cargo.toml:27`. | missing feature boundary | **M** | Introduce one `documents` feature on `phoenix-tools` (optional `phoenix-documents`) and split read/write features inside documents; keep the tool registrations behind it. |
| CS-05 | **MCP document tools are lock-only, not compiled.** | `phoenix-mcp/Cargo.toml:13,18`; no `bundled-mcp`/`computer-controller` enablement in any manifest. | negative (no action) | - | Keep it that way; a future `bundled-mcp` enablement would add umya/docx/image/lopdf 0.45 to the server. |
| CS-06 | **iroh/peer is lock-only and correctly opted out.** | `Cargo.toml:315-318`; `phoenix-runtime/Cargo.toml:14-15`; no `features = ["peer"]` anywhere. | negative (no action) | - | Keep the workspace opt-out; document that standalone `phoenix-runtime` builds still compile 260 lock packages. |
| CS-07 | **The lock cannot answer "what compiles".** 349 packages sit in the optional union; only a metadata/tree report can prove the compiled set. | `Cargo.lock` (1,217 entries); closure scan described above. | measurement gap | **L** | Add a CI step that records `cargo tree -p phoenix-cli -e features` (or `cargo metadata`) per profile and diffs it; never infer compilation from the lock. |

---

## 2. Dev-vs-production leakage

| ID | Finding | Evidence | Class | Severity | Recommended action |
|---|---|---|---|---|---|
| CS-08 | **There is no root `.dockerignore`, so `deploy/.dockerignore` is inert.** Docker only reads `.dockerignore` at the build-context root; CI and compose both use the repository root as context. The builder stage then runs `COPY . .`, so live `.env`, `phoenix.toml`, `.phoenix/`, `agent-workspace/`, `seed/`, `tests/`, `examples/`, `config/qa/`, `.zcode/` and any local data directory enter the build context and the builder layer. | `deploy/docker-compose.yml:9-10` (`context: ..`); `.github/workflows/production-verification.yml:255-256` (`docker build ... .`); `deploy/Dockerfile.production:20` (`COPY . .`); root has no `.dockerignore` (`Test-Path .dockerignore` = False; only `deploy/.dockerignore` is tracked); `.env` and `phoenix.toml` exist at the root. | packaging leak (secrets/dev data into build context) | **H** | Move/duplicate the ignore file to the repository root (or set the context to a staged directory). At minimum exclude `.env*`, `phoenix.toml`, `llm.yaml`, `.phoenix*`, `seed/`, `tests/`, `examples/`, `config/qa/`, `.zcode/`, `.zwork/`, `agent-workspace/`, `.superpowers/`, `apps/*/target`, `frontend/node_modules`. Add a CI assert that the context contains no `.env`/`phoenix.toml`. |
| CS-09 | **Packaging defaults to the debug profile.** A caller who omits `--profile` packages `target/debug/phoenix.exe`. | `scripts/package-production.mjs:20` (`profile: "debug"`), `:34` allows debug, `:150` resolves `target/<profile>`. The PowerShell pipeline passes `release` by default, but the Node entry point does not. | dev artifact reachable by the production path | **M** | Default to `release`, or require `--profile` explicitly; keep debug only behind an explicit flag with a manifest marker. |
| CS-10 | **Sandbox helper binaries are not packaged, but the runtime looks for them next to `phoenix.exe`.** | `phoenix-sandbox/src/wrap.rs:50` ("helper binary was not found next to the phoenix ..."), `src/windows.rs:83` (`phoenix-sandbox-run.exe`), `src/linux.rs:6-9` (`bwrap`); `scripts/package-production.mjs:157` copies only the `phoenix` binary; no build/install script builds `phoenix-sandbox-run` or `bwrap` (`grep` over `powershell/`). Sandbox is off in the live and production profiles (`phoenix.toml:547`, `deploy/phoenix.production.toml:60` `process_sandbox = "disabled"`), so this is latent. | missing runtime artifact | **M** | Either stage both helper binaries when the sandbox feature is enabled, or make the sandbox fail closed with an explicit "unsupported in this package" error and document it. |
| CS-11 | **A stale tray script is tracked inside an ignored runtime directory.** `.phoenix/` is gitignored, yet `.phoenix/tray/tray.ps1` is tracked and differs from the canonical `powershell/runtime/tray.ps1` (SHA-256 `F6D2F836…` vs `DB9DE51C…`). The binary embeds the canonical one (`phoenix-cli/src/server/tray.rs:8`). | `git ls-files .phoenix`; `Get-FileHash` pair. | stale tracked copy | **L** | `git rm --cached .phoenix/tray/tray.ps1`; keep `.phoenix/` fully ignored. |
| CS-12 | **Agent scratch is tracked in the repository.** `.zcode/plans/plan-sess_….md` (5,741 B) is committed; `.zcode/`/`.zwork/` are not in `.gitignore`. | `git ls-files .zcode`; `.gitignore` has no `.zcode`/`.zwork` rule. | dev scratch in tree | **L** | Remove from tracking and add `/.zcode/` and `/.zwork/` to `.gitignore`. |
| CS-13 | **The frontend resolver still has multiple roots**, so a second deployed copy can silently win again (DUP-33 was resolved by deleting the AppData copy, not by removing the lookup). | `phoenix-api/src/lib.rs:1572-1589`: `PHOENIX_FRONTEND_DIR`, then `frontend/dist` relative to cwd, then `%APPDATA%\phoenix\frontend\dist`; `frontend.rs:11-25` serves a diagnostic when missing. | two-copy surface | **L** | Keep one canonical location; log which root was chosen at startup and add a test that a stale AppData copy is never preferred over the packaged dist. |
| CS-14 | **A documentation file is shipped as the package README.** | `scripts/package-production.mjs:184` copies `docs/implementation/PRODUCTION_PACKAGING.md` to `README.md`; asserted by `scripts/package-production.test.mjs:100,179-190`. | docs in package | **L** (accepted) | Keep; it is the operator contract and is path-tested. |
| CS-15 | **The verification binary is correctly gated.** | `phoenix-cli/Cargo.toml:15-18` `required-features = ["verification-runtime"]`; feature is not enabled by any default. | negative (no action) | - | Keep. |
| CS-16 | **The package allowlist is tested for dev material.** | `scripts/package-production.test.mjs:94-127` asserts the exact runtime tree and bans `target/tests/seed/node_modules/qa/docs/.verification/.git/benches/examples`. | negative (no action) | - | Keep this test as the packaging gate. |

---

## 3. Repo hygiene

| ID | Finding | Evidence | Class | Severity | Recommended action |
|---|---|---|---|---|---|
| CS-17 | **Compiled Windows binaries are tracked in git.** Three `.exe` files plus a compiled `icon.o`. `docs/ARCHITECTURE.md:2355` already records them as dead (DUP-010) but they are still present. | `git ls-files apps/desktop/bin` → `PhoenixApp.exe` (220,672 B), `PhoenixAppConsole.exe` (221,184 B), `PhoenixTest.exe` (15,872 B); `apps/downloader/resources/icon.o`; source exists at `apps/desktop/src/PhoenixApp.cs`. | committed build output | **M** | `git rm` the executables and `icon.o`; add `apps/desktop/bin/` and `*.o` to `.gitignore`; build them from source. |
| CS-18 | **Nested cargo target directories remain inside the repo.** | `apps/downloader/target` = 5.4 MB; `frontend/src-tauri/target` = ~0 MB (ignored via `.gitignore:10-11`). Root `target/` is absent. | stale build trees | **L** | Delete both; they are ignored and re-creatable. |
| CS-19 | **Stray frontend test logs.** 15 `.tmp_test_*.log` files (~2 MB each) remain. | `frontend/.tmp_test_{all,all2,final,final2,final3,link,link2,r4,r6,r6b,r7,r7b,r8,subset,wf}.log`; ignored by the `*.log` rule. | temp files | **L** | Delete; they are covered by `.gitignore` already. |
| CS-20 | **A local run config points at a data directory that no longer exists.** | `.phoenix-agent-run.toml:17` `path = "phoenix.surrealdb"`; `Test-Path phoenix.surrealdb` = False (archived per register R5.3). No stale `LOCK` is present. | orphaned data reference | **L** | Repoint the local file at the live `ws://127.0.0.1:8000` endpoint or delete the stale key. Do **not** recreate the nested data dir; never touch `%APPDATA%\phoenix\surreal-data`. |
| CS-21 | **Two crates are dead weight in the tree.** `phoenix-python` is an empty crate with ten dependencies; `phoenix-workflow` is an orphan excluded from the workspace. | `phoenix-python/Cargo.toml:9-19` + 0-byte `src/lib.rs`; root `Cargo.toml:13` excludes `phoenix-workflow` (~500 KB of source). Register T21/PA-08 already track both. | dead/archived code | **M** | Remove `phoenix-python` from `phoenix-tools` and the workspace after the register's baseline update; decide explicitly (wire or archive outside the tree) for `phoenix-workflow`. |
| CS-22 | **`Cargo.lock` is not stale.** All 166 workspace manifests are represented; only excluded `phoenix-workflow` is absent. | Manifest-vs-lock name scan. | negative (no action) | - | Keep `--locked` in release builds. |
| CS-23 | **Root launcher shims duplicate the canonical entrypoints.** Intentional one-release window (PowerShell Wave 6). | `setup.ps1:1`, `start.ps1:1`, `install.ps1:1`, `dev-backend.ps1:1`, `scripts/*.ps1` all say "Compatibility shim - canonical home: powershell/..."; register DUP-35. | intentional shim | **L** | Retire after the one-release window; do not add new shims. |

---

## 4. Separation gaps

| ID | Finding | Evidence | Class | Severity | Recommended action |
|---|---|---|---|---|---|
| CS-24 | **Duplicate parity API crates are compiled into the shipped server.** `phoenix-api` depends on five parity crates plus three company parity crates; several are also default members. The register already classifies the route surface as duplicated (DUP-29 / API audit F01). | `phoenix-api/Cargo.toml:11-12,15-17,19-21`; root `default-members` `Cargo.toml:15-27`; `phoenix-api-parity-ext` etc. in `members`. | host compiles duplicate plugin surface | **H** | Finish the parity consolidation (one route surface), then drop the parity crates from `phoenix-api` and from `default-members`. Until then, a server profile compiles both copies of the goal-plan/office/peer handlers. |
| CS-25 | **The interactive TUI is compiled into the server binary.** There is no server/desktop feature split in the CLI. | `phoenix-cli/Cargo.toml:91-94` (`ratatui`, `crossterm`, `phoenix-tui`, `phoenix-tui-session` unconditional); `cli.rs:91` `Tui` command; only features are `verification-runtime` and `tokio-console` (`Cargo.toml:20-22`). | binary/server+dev modes not gated | **M** | Add a `tui` (or `desktop`) feature; gate the `Tui` command, `commands/tui*`, the TUI dependencies and `phoenix-agent-terminal-ui` usage. |
| CS-26 | **`phoenix-tools` compiles every plugin unconditionally.** Nothing lets a server profile drop a plugin it does not mount. | `phoenix-tools/Cargo.toml:18-62`: browser, graph-engine, documents, mcp, office, python, agent-eye, kanban, journal, groupchat, research, skills, scheduler, environments, filesystem, bash, web, sandbox, ... all normal dependencies. `phoenix-host-composition/Cargo.toml:17-64` similarly pulls evolution, learning, swarm, workforce, etc. | plugin code compiled into hosts | **M** | Group plugin dependencies behind coarse features (`documents`, `mcp`, `office`, `graph`, `desktop`) matching the composition sets; measure with `cargo tree` before/after. |
| CS-27 | **Test helpers are compiled into production APIs without a feature or `cfg`.** | `phoenix-utils-absolute-path/src/absolute_path/mod.rs:226` `pub mod test_support` (no `#[cfg(test)]`); `phoenix-plugin-sdk/src/context.rs:249` `#[doc(hidden)] pub fn for_test`; `phoenix-tui-render/src/support/color.rs:24` `pub fn pin_truecolor_for_tests`; `phoenix-pipeline/src/hooks.rs:569` `pub fn test_call`. | test logic in runtime modules | **L** | Add `#[cfg(test)]` or a `test-support` feature; keep `#[doc(hidden)]` only as a last resort. |
| CS-28 | **Large test modules live inside production source files.** 25 files have a trailing `#[cfg(test)] mod` of at least 800 lines; the top three are `phoenix-agent/src/lib.rs` (6,646 test lines, 40%), `phoenix-api/src/lib.rs` (4,085, 39%) and `phoenix-tools/src/lib.rs` (3,839, 33%). `phoenix-provider-formats/src/formats/openai.rs` is 67% tests. | Scan over `crates/**/*.rs` (last `#[cfg(test)] mod`, line counts). | mixed runtime/test modules | **L** | Move the largest suites to `tests/` integration targets or `*_test.rs` modules; this is architecture hygiene, not a production leak (`#[cfg(test)]` is excluded from `cargo build`). |
| CS-29 | **`test-support` does not leak into production.** The only enablement is a dev-dependency, and resolver 2 keeps dev features out of normal builds. | `phoenix-memory-support/Cargo.toml:40-41` (dev-dependencies) → `phoenix-memory-service/Cargo.toml:9`; `lifecycle_jobs/mod.rs:1081` `#[cfg(any(test, feature = "test-support"))]`. | negative (no action) | - | Keep resolver = 2 and the dev-dependency placement. |

---

## 5. Duplication leftovers not covered by the register

Quick scan for identical 6+ line blocks (normalized whitespace, comments excluded) over
`scripts/`, `powershell/` and `config/`: 155 files scanned, 76 six-line clusters shared by
at least two files. The Rust clusters are **not** redone here - the re-audit
(`423783d6`) already records `apply_goal_plan` 230 lines, `connect` 132, `generate_goal_plan`
91, `estimator_counts…` 67 and the provider stream bodies 55, plus N-01 whole-file copies.

| ID | Duplicate block | Evidence | Class | Severity | Recommended action |
|---|---|---|---|---|---|
| CS-30 | `Resolve-PhoenixRepoSlug` copied verbatim (~15 lines) | `powershell/entrypoints/install-surrealdb.ps1:31-47`, `powershell/entrypoints/install.ps1:32-48`, `powershell/shared/Phoenix.Repo.ps1:42-...` | logic copy | **L** | Both entrypoints should dot-source `Phoenix.Repo.ps1` and call the shared function. |
| CS-31 | `Get-RelativePath` copied verbatim | `powershell/qa/gates/qa-delete-gate.ps1:52-58`, `qa-mirror-manifest.ps1:38-44`, `qa-plugin-format.ps1:48-54` | logic copy | **L** | Move to `powershell/qa/lib/qa-source-scan.ps1` (or a shared helper) and import it. |
| CS-32 | `Assert-Equal` copied verbatim | `powershell/tests/Phoenix.Build.Tests.ps1:6`, `Phoenix.DotEnv.Tests.ps1:5`, `Phoenix.Toml.Tests.ps1:5` | test helper copy | **L** | One `powershell/tests/TestHelpers.ps1`. |
| CS-33 | Repository-root discovery loop copied | `powershell/entrypoints/dev-backend.ps1:59-66`, `powershell/entrypoints/package-windows.ps1:13-20` | logic copy | **L** | Use `Phoenix.Build.ps1`'s root resolver (or one shared function). |
| CS-34 | `invokedDirectly` boilerplate copied | `scripts/generate-model-config.mjs:618-621,628`, `scripts/generate-model-rules.mjs:215-218,225` | script boilerplate | **L** | Extract a tiny `isMain(import.meta.url)` helper into `scripts/lib/`. |
| CS-35 | Rust duplicates | See re-audit top-15 and N-01 (whole-file copies of `daemon_client.rs`/`direct_transport.rs`, `keybindings.rs` near-copies, storage constructor boilerplate N-03). | logic copy | (per register) | Follow the register/re-audit; do not re-open here. |

---

## Ranked findings (top 10)

| # | ID | Severity | One-line |
|---|---|---|---|
| 1 | CS-01/CS-02 | H | `--no-default-features` does not drop code-mode/computer/multimodal: every consumer re-enables `phoenix-tools` defaults. |
| 2 | CS-08 | H | No root `.dockerignore`; `deploy/.dockerignore` is inert, so live `.env`/`phoenix.toml`/dev data enter the Docker build context. |
| 3 | CS-24 | H | Duplicate parity API crates are compiled into the shipped server. |
| 4 | CS-03 | M | tree-sitter is compiled despite the root opt-out, because graph-engine's default re-enables it. |
| 5 | CS-04 | M | PDF/XLSX parsing is not feature-scoped; it cannot be dropped from a document-less server. |
| 6 | CS-09 | M | `package-production.mjs` defaults to the debug profile. |
| 7 | CS-10 | M | Sandbox helper binaries are not packaged although the runtime requires them when the sandbox is enabled. |
| 8 | CS-17 | M | Three compiled `.exe` files and an `icon.o` are tracked. |
| 9 | CS-21 | M | `phoenix-python` (empty, ten deps) and orphan `phoenix-workflow` remain in the tree. |
| 10 | CS-25/CS-26 | M | TUI and every plugin are compiled into the server with no feature boundary. |

## Action list (safest first)

1. **Hygiene, no build impact:** remove tracked `.exe`/`icon.o` (CS-17), untrack
   `.phoenix/tray/tray.ps1` (CS-11) and `.zcode/` (CS-12), delete nested `target/` dirs
   (CS-18) and frontend temp logs (CS-19), fix the stale data path in
   `.phoenix-agent-run.toml` (CS-20).
2. **Packaging safety:** add a root `.dockerignore` and a CI assert (CS-08); default
   `package-production.mjs` to `release` (CS-09); stage or explicitly reject the sandbox
   helpers (CS-10).
3. **Feature plumbing:** set `default-features = false` on the `phoenix-tools`,
   `phoenix-graph-engine` and `phoenix-documents` workspace entries; update consumers;
   then finish PA-10 gating crate by crate with the per-feature `cargo check` gates from
   the separation plan (CS-01…CS-04).
4. **Server/desktop split:** add the `tui` feature and the plugin-group features
   (CS-25, CS-26); keep every feature reachable in at least one profile.
5. **Duplicate surface:** finish parity API consolidation before removing the parity
   crates from `phoenix-api` and `default-members` (CS-24).
6. **Dead code:** remove `phoenix-python`; decide wire-or-archive for `phoenix-workflow`
   (CS-21).
7. **Scripts:** extract the five duplicated PowerShell/JS blocks (CS-30…CS-34); retire
   the root shims after the one-release window (CS-23).
8. **Measurement:** add a CI `cargo tree`/metadata report per profile so "what compiles"
   is evidence, never lock inference (CS-07).

## Verified clean / negative results

- `Cargo.lock` is in sync with every workspace manifest (CS-22); no stale lock.
- No nested `phoenix.surrealdb` data dir or stale `LOCK` file exists; the AppData
  datastore was not touched (CS-20 note).
- MCP document tools and iroh/peer are lock-only, not compiled (CS-05, CS-06).
- The production package allowlist is exact and tested against dev material (CS-16);
  the verification binary is feature-gated (CS-15).
- `test-support` does not leak into production builds under resolver 2 (CS-29).
- No debug/dev routes or `cfg!(debug_assertions)` production switches were found;
  `ServeArgs` is empty and the frontend handler serves a diagnostic, never a dev
  redirect (`phoenix-api/src/frontend.rs:11-25`).
- Platform-specific code is correctly `cfg(windows)`/`cfg(unix)` gated in the CLI.

## Caveats

- `cargo` was not run (docs-only constraint), so compiled-set claims come from manifests
  and feature unification, not from a build. The lock closures are name-based upper
  bounds.
- The working tree changed concurrently during the audit; counts were taken from the
  paths cited and may shift with the other session's commits.
- The 6-line block scan is a normalized-text approximation; a one-token difference
  splits a cluster. Rust clusters were intentionally not re-measured.
- Test-tail line counts are a heuristic (last `#[cfg(test)] mod` in a file), not a
  measure of test quality.

---

## Feature-boundary fix status (2026-12-06, base 99e70da3)

Appended by the feature-boundary fix lane. No `cargo` command was run. CS-03, CS-04 and
CS-01/CS-02 are fixed in the working tree, with the manifests left **uncommitted** for
the verification queue. The dependency chain below is the pre-fix evidence for
CS-01/CS-02.

### CS-03 - tree-sitter pass-through (fixed in working tree)

- `crates/plugins/memory/phoenix-graph-engine/Cargo.toml`: `default = []` (was
  `["tree-sitter"]`). The `tree-sitter` feature still forwards to
  `phoenix-codegraph/tree-sitter`.
- `crates/plugins/tools/phoenix-tools/Cargo.toml`: new
  `tree-sitter = ["phoenix-graph-engine/tree-sitter"]` feature, included in the
  interactive default set.
- `crates/plugins/tools/phoenix-tools/src/lib.rs:17`: the `code_graph` re-export is
  now `#[cfg(feature = "tree-sitter")]`.
- `crates/hosts/phoenix-host-composition/Cargo.toml:21` and
  `crates/hosts/phoenix-cli/Cargo.toml:45` forward the feature; both defaults include
  it, so desktop behaviour is unchanged.
- `phoenix-codegraph` keeps its own `default = ["tree-sitter"]` for standalone builds;
  the workspace entry (`Cargo.toml:257`) still opts out.

### CS-04 - documents feature boundary (fixed in working tree)

- `phoenix-documents`: `default = ["pdf", "xlsx"]`; `pdf = ["dep:pdf-extract"]`;
  `xlsx = ["xlsx-read", "xlsx-write"]`; `xlsx-read = ["dep:calamine"]`;
  `xlsx-write = ["dep:rust_xlsxwriter"]`. `calamine` and `pdf-extract` are now
  `optional = true`.
- `parse.rs`: `parse_pdf` is gated on `pdf` and `parse_spreadsheet` on `xlsx-read`,
  each with a no-feature fallback returning `ParseError::UnsupportedFormat`; the PDF
  test is gated on `pdf`.
- `generate.rs`: the xlsx write path and its test are gated on `xlsx-write`.
- `phoenix-tools`: `documents = ["dep:phoenix-documents"]`,
  `documents-pdf = ["documents", "phoenix-documents/pdf"]`,
  `documents-xlsx = ["documents", "phoenix-documents/xlsx"]`, all in the interactive
  default set; the dependency is `default-features = false` and the two
  `phoenix_documents` re-exports in `src/lib.rs` are gated on `documents`.
- `phoenix-host-composition` and `phoenix-cli` forward `documents` in their feature
  sets and defaults.

### CS-01/CS-02 - `--no-default-features` dependency chain (not fixed here)

Cargo resolver 2 unifies a feature across every normal dependent of a package:
`--no-default-features` only drops the selected package's own defaults, never the
defaults that other packages in the same graph request. `phoenix-tools` has no
`default-features = false` edge anywhere, so its defaults are always on.

| # | Consumer re-enabling `phoenix-tools` defaults | Manifest:line |
|---|---|---|
| 1 | `phoenix-tools` own default set (`code-mode`, `computer`, `multimodal`, ...) | `crates/plugins/tools/phoenix-tools/Cargo.toml:15-23` |
| 2 | Workspace dependency entry (no `default-features = false`) | `Cargo.toml:298` |
| 3 | `phoenix-api` | `crates/hosts/phoenix-api/Cargo.toml:73` |
| 4 | `phoenix-api-execution` | `crates/hosts/phoenix-api-execution/Cargo.toml:22` |
| 5 | `phoenix-api-kernel` | `crates/hosts/phoenix-api-kernel/Cargo.toml:23` |
| 6 | `phoenix-api-collaboration` | `crates/hosts/phoenix-api-collaboration/Cargo.toml:20` |
| 7 | `phoenix-api-integrations` | `crates/hosts/phoenix-api-integrations/Cargo.toml:20` |
| 8 | `phoenix-api-core` | `crates/hosts/phoenix-api-core/Cargo.toml:22` |
| 9 | `phoenix-api-company-enterprise` | `crates/hosts/phoenix-api-company-enterprise/Cargo.toml:18` |
| 10 | `phoenix-api-parity-rest` | `crates/hosts/phoenix-api-parity-rest/Cargo.toml:23` |
| 11 | `phoenix-api-parity-ext` | `crates/hosts/phoenix-api-parity-ext/Cargo.toml:18` |
| 12 | `phoenix-agent` | `crates/plugins/agents/phoenix-agent/Cargo.toml:24` |
| 13 | `phoenix-harness` | `crates/plugins/learning/phoenix-harness/Cargo.toml:17` |
| 14 | `phoenix-evolution` | `crates/plugins/learning/phoenix-evolution/Cargo.toml:19` |
| 15 | `phoenix-orchestrator` | `crates/plugins/delegation/phoenix-orchestrator/Cargo.toml:34` |
| 16 | `phoenix-host-composition` (also defaults the same features) | `crates/hosts/phoenix-host-composition/Cargo.toml:68` (defaults at `:12`) |
| 17 | `phoenix-cli` (also forwards and defaults the same features) | `crates/hosts/phoenix-cli/Cargo.toml:125` (features `:35-45`) |

Chain for `cargo build -p phoenix-cli --no-default-features`: the CLI still depends on
`phoenix-tools` (row 17), `phoenix-host-composition` (row 16), `phoenix-api` (row 3),
`phoenix-agent` (row 12), `phoenix-orchestrator` (row 15) and the rest of the API/host
set, so `phoenix-tools` is built once with the union of all requested features - the
defaults from rows 1-17. `phoenix-code-mode` is also a workspace member
(`Cargo.toml:92`), so a `--workspace` build compiles Boa regardless. The fix needs
`default-features = false` on the workspace entry and on every consumer that does not
need a subsystem (rows 3-17), plus the PA-10 source gating.

### CS-01/CS-02 fix - leaf defaults removed (working tree)

- `crates/plugins/tools/phoenix-tools/Cargo.toml`: `default = []` (was the seven
  interactive features). Every subsystem is still a named feature; nothing was deleted.
- `Cargo.toml`: the workspace entry is now
  `phoenix-tools = { path = "crates/plugins/tools/phoenix-tools", default-features = false }`,
  so all 15 consumers inherit defaults off. `phoenix-orchestrator` consumes it only as a
  dev-dependency.
- `crates/hosts/phoenix-cli/Cargo.toml`: `phoenix-host-composition = { workspace = true,
  default-features = false }`. The CLI's own `default` still forwards all five features
  to host-composition and phoenix-tools, so the interactive/desktop build is unchanged.
- Opt-ins for source that is not cfg-gated:
  - `phoenix-api`: `features = ["multimodal"]` (`routes/integrations/multimodal_voice.rs`
    uses `phoenix_tools::{wake_word, audio}`);
  - `phoenix-api-parity-rest`: `features = ["multimodal"]` (`office.rs` uses `vision`,
    `ocr`, `audio`);
  - `phoenix-api-execution`: `features = ["computer"]` (`execution/operator.rs`).
- `phoenix-host-composition` keeps its own default set because it owns the desktop
  composition. The CLI edge opts out, so `-p phoenix-cli --no-default-features` does not
  inherit it.

Feature matrix ("default" = the package's own default feature set; "always" = enabled
by a normal dependency edge regardless of defaults):

| `phoenix-tools` feature | tools default | host-composition default | CLI default | always-on consumer |
|---|---|---|---|---|
| `code-mode` | no | yes | yes | - |
| `computer` | no | yes | yes | `phoenix-api-execution` |
| `multimodal` | no | yes | yes | `phoenix-api`, `phoenix-api-parity-rest` |
| `documents` | no | yes | yes | - |
| `documents-pdf` | no | yes | yes | - |
| `documents-xlsx` | no | yes | yes | - |
| `tree-sitter` | no | yes | yes | - |

Effective set for `cargo check -p phoenix-cli --no-default-features`: `computer`
(execution) and `multimodal` (api, parity-rest) are compiled; `code-mode`, `documents`
and `tree-sitter` are not. `phoenix-code-mode` is reachable only through
`phoenix-tools/code-mode`, and `boa_engine` is a dependency only of
`phoenix-code-mode`, so the expected tree probe is empty:

```text
cargo tree -p phoenix-cli --no-default-features -e features | rg boa   # expected: no output
```

Static checks already run for this fix: `python` `tomllib` parsed the root manifest and
the five touched crate manifests (OK); every optional dependency of `phoenix-tools`
(`phoenix-code-mode`, `phoenix-computer`, `phoenix-documents`, `phoenix-multimodal`) is
named with `dep:` in a feature, as is the CLI's optional `console-subscriber`; and a
manifest scan shows every `phoenix-tools` edge resolves to `default-features = false`
(the only explicit feature requests are the three opt-ins above).

### Verification commands for the uncommitted manifests

```text
cargo check -p phoenix-documents --no-default-features
cargo check -p phoenix-documents --no-default-features --features pdf
cargo check -p phoenix-documents --no-default-features --features xlsx-read
cargo check -p phoenix-documents --no-default-features --features xlsx-write
cargo check -p phoenix-documents
cargo check -p phoenix-graph-engine --no-default-features
cargo check -p phoenix-graph-engine --features tree-sitter
cargo check -p phoenix-tools --no-default-features
cargo check -p phoenix-tools
cargo check -p phoenix-cli
cargo tree -p phoenix-cli -e features | rg "tree-sitter|calamine|pdf-extract"
```

TOML parse check already run for every touched manifest:
`python -c "import tomllib, pathlib; ..."` returned OK for the root and the five
crate manifests. Every optional dependency is referenced with `dep:` in its feature.

### Verification commands for CS-01/CS-02 (queued; cargo not run in this lane)

```text
cargo check -p phoenix-cli --no-default-features
cargo check -p phoenix-cli
cargo tree -p phoenix-cli --no-default-features -e features | rg boa
```
