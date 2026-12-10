# PowerShell Organization Plan — One Root Folder, Reusable Modules, No Duplication

> **Point-in-time document (2026-12-05).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move every operational PowerShell file into one well-organized root folder with clear subfolders, proper names, shared reusable modules and zero duplicated logic — while keeping every existing command working through compatibility shims until references are migrated.

**Architecture:** New root folder **`powershell/`** becomes the single home for all `.ps1` code. Public entry points keep their familiar filenames inside `powershell/entrypoints/`; all shared logic is extracted once into `powershell/shared/Phoenix.<Domain>.ps1` modules that entry points dot-source. Old paths (`setup.ps1`, `scripts/config.ps1`, …) become thin forwarding shims for one release, then are deleted only after a repo-wide reference scan proves zero consumers. Rust `include_str!` for the tray script moves with the file.

**Tech Stack:** PowerShell 5.1 + `pwsh` 7, `scripts/config.ps1` data sources (`config/endpoints.json`, `config/versions.json`), Cargo builds (`C:\phx-t`, `-j 1`), Bun frontend tooling, GitHub Actions workflows.

**Spec:** `docs/consolidation/DUPLICATION-REGISTER.md` (DUP-35…DUP-39), `docs/consolidation/audits/build-config-duplication.md` (T1–T23, P1–P4, G1–G6, F1–F6).

## Global Constraints

- No entry point is renamed in the same change that moves it. Public filenames
  (`setup.ps1`, `start.ps1`, `install.ps1`, …) stay identical inside the new folder.
- Every moved file keeps working from its old path via a ≤5-line forwarding shim for
  one release. Docs/workflows/Rust are migrated to the new path in the same wave.
- Shared modules have **no side effects on dot-source** except defining constants/functions
  (the current `scripts/config.ps1` fail-closed validation is preserved exactly).
- One implementation per shared concern: config, console output, process launch, build
  target/jobs/sccache, repo bootstrap, frontend build, SurrealDB resolution, health waits,
  TOML/engine helpers, QA scanning.
- Reference census before every move: `rg "<oldpath>|<filename>" .` excluding
  `target/`, `node_modules/`, `.git/`, plus `.github/workflows`, docs and Rust `include_str!`.
- Verification per wave: PowerShell parser check on every moved file
  (`[System.Management.Automation.Language.Parser]::ParseFile`), the affected Node tests,
  and the entry point's own dry modes where they exist (`-NoBuild`, `-NoLaunch`).
- One cargo command at a time on this host; Rust-touching waves (tray `include_str!`) run
  only when the `C:\phx-t` lock is free.

## Target folder tree

```text
powershell/
  README.md                     # index: every file, tier, purpose, how to run it
  entrypoints/                  # Tier 1 user commands (filenames unchanged)
    setup.ps1                   # was ./setup.ps1
    install.ps1                 # was ./install.ps1
    install-surrealdb.ps1       # was ./install-surrealdb.ps1
    package-windows.ps1         # was ./package-windows.ps1
    start.ps1                   # was ./start.ps1
    dev-backend.ps1             # was ./dev-backend.ps1
  shared/                       # Tier 1/2 reusable modules (dot-sourced, no side effects)
    Phoenix.Config.ps1          # was scripts/config.ps1 (endpoints/versions/target dir)
    Phoenix.Console.ps1         # Write-Step/Ok/Info/Note/Fail (from setup.ps1 + dev-backend.ps1)
    Phoenix.Process.ps1         # WMI detached launch, stop-on-port, Wait-PhoenixHealth
    Phoenix.Build.ps1           # target-dir resolution, Get-SafeJobCount, one sccache policy
    Phoenix.Repo.ps1            # Resolve-PhoenixRepoSlug + remote config bootstrap
    Phoenix.Frontend.ps1        # bun install + bun run build (setup/package-windows)
    Phoenix.Surreal.ps1         # exe resolution/probe, Test-PortListening, auth, server start
    Phoenix.Toml.ps1            # the ONE PowerShell TOML reader (documented subset)
    Phoenix.DotEnv.ps1          # Get/Set-DotEnvValue (from setup.ps1)
  build/                        # Tier 2 build/deploy helpers
    build-fast.ps1              # was scripts/build-fast.ps1
    build-production.ps1        # was scripts/build-production.ps1
    deploy-production.ps1       # was scripts/deploy-production.ps1
    install-rust-tools.ps1      # was scripts/install-rust-tools.ps1
    generate-endpoint-env.ps1   # was scripts/generate-endpoint-env.ps1
  dev/
    dev-web.ps1                 # was scripts/dev-web.ps1
  runtime/                      # Tier 2 runtime helpers
    tray.ps1                    # was scripts/tray.ps1 (Rust include_str! moves too)
    backup-db.ps1               # was scripts/backup-db.ps1
    container-engine.ps1        # was scripts/container-engine.ps1
  qa/
    gates/
      check-endpoint-drift.ps1
      check-parity-drift.ps1
      check-rust-format.ps1
      verify-hardcodes.ps1
      verify-production.ps1
      qa-delete-gate.ps1
      qa-mirror-manifest.ps1
      qa-plugin-format.ps1
      qa-plugin-reachability.ps1
    smoke/
      auth_smoke.ps1
      smoke-service.ps1
      qa-crud-smoke.ps1
      verify-botmode-kanban.ps1
    lib/
      qa-source-scan.ps1        # was scripts/lib/qa-source-scan.ps1 → becomes Phoenix.Qa.ps1 content
  tests/
    Phoenix.Config.Tests.ps1    # plain-assertion module tests (no new dependency)
    Phoenix.Process.Tests.ps1   # health-wait/LAUNCH arg-shape tests with fakes
    Phoenix.Build.Tests.ps1     # target-dir/job-count/sccache policy tests
    Phoenix.Repo.Tests.ps1      # slug/bootstrap selection tests
```

Root entry points (`.\setup.ps1`, `.\start.ps1`, …) remain as thin shims during the
transition release:

```powershell
# .\setup.ps1  (compatibility shim — canonical: powershell/entrypoints/setup.ps1)
throw "moved: run .\powershell\entrypoints\setup.ps1 (this shim forwards during the transition)"
. (Join-Path $PSScriptRoot 'powershell\entrypoints\setup.ps1') @args
```

Preferred shim form (forwards arguments and exit behavior):

```powershell
& (Join-Path $PSScriptRoot 'powershell\entrypoints\setup.ps1') @args
exit $LASTEXITCODE
```

`scripts/` keeps only non-PowerShell code (`.mjs`, `.sh`, `lib/fs-walk.mjs`, etc.) after
the move. Shell scripts (`setup.sh`, `install.sh`) are **out of scope** for this plan and
stay in place; their shared facts still come from `config/*.json`.

## Naming rules

- Folders: lowercase, one word (`entrypoints`, `shared`, `build`, `dev`, `runtime`, `qa`, `tests`).
- Entrypoint files: keep today's exact filenames (public commands, docs, muscle memory).
- Shared modules: `Phoenix.<Domain>.ps1` (PascalCase domain), functions inside use
  approved PowerShell verbs (`Get-`, `Set-`, `Test-`, `Resolve-`, `Invoke-`, `Wait-`, `Start-`).
- QA gates keep their names under `qa/gates/`; smoke tests under `qa/smoke/`.
- No file is renamed and moved in the same commit. Move first (shim), rename in a later
  wave only with a reference scan.

## Complete file map (all 30 current .ps1 files)

| Current path | New path | Tier |
|---|---|---|
| `setup.ps1` | `powershell/entrypoints/setup.ps1` | 1 |
| `install.ps1` | `powershell/entrypoints/install.ps1` | 1 |
| `install-surrealdb.ps1` | `powershell/entrypoints/install-surrealdb.ps1` | 1 |
| `package-windows.ps1` | `powershell/entrypoints/package-windows.ps1` | 1 |
| `start.ps1` | `powershell/entrypoints/start.ps1` | 1 |
| `dev-backend.ps1` | `powershell/entrypoints/dev-backend.ps1` | 1 |
| `scripts/config.ps1` | `powershell/shared/Phoenix.Config.ps1` | 1 |
| `scripts/build-fast.ps1` | `powershell/build/build-fast.ps1` | 2 |
| `scripts/build-production.ps1` | `powershell/build/build-production.ps1` | 2 |
| `scripts/deploy-production.ps1` | `powershell/build/deploy-production.ps1` | 2 |
| `scripts/install-rust-tools.ps1` | `powershell/build/install-rust-tools.ps1` | 2 |
| `scripts/generate-endpoint-env.ps1` | `powershell/build/generate-endpoint-env.ps1` | 2 |
| `scripts/dev-web.ps1` | `powershell/dev/dev-web.ps1` | 2 |
| `scripts/tray.ps1` | `powershell/runtime/tray.ps1` | 2 |
| `scripts/backup-db.ps1` | `powershell/runtime/backup-db.ps1` | 2 |
| `scripts/container-engine.ps1` | `powershell/runtime/container-engine.ps1` | 2 |
| `scripts/check-endpoint-drift.ps1` | `powershell/qa/gates/check-endpoint-drift.ps1` | 3 |
| `scripts/check-parity-drift.ps1` | `powershell/qa/gates/check-parity-drift.ps1` | 3 |
| `scripts/check-rust-format.ps1` | `powershell/qa/gates/check-rust-format.ps1` | 3 |
| `scripts/verify-hardcodes.ps1` | `powershell/qa/gates/verify-hardcodes.ps1` | 3 |
| `scripts/verify-production.ps1` | `powershell/qa/gates/verify-production.ps1` | 3 |
| `scripts/qa-delete-gate.ps1` | `powershell/qa/gates/qa-delete-gate.ps1` | 3 |
| `scripts/qa-mirror-manifest.ps1` | `powershell/qa/gates/qa-mirror-manifest.ps1` | 3 |
| `scripts/qa-plugin-format.ps1` | `powershell/qa/gates/qa-plugin-format.ps1` | 3 |
| `scripts/qa-plugin-reachability.ps1` | `powershell/qa/gates/qa-plugin-reachability.ps1` | 3 |
| `scripts/qa-crud-smoke.ps1` | `powershell/qa/smoke/qa-crud-smoke.ps1` | 3 |
| `scripts/auth_smoke.ps1` | `powershell/qa/smoke/auth_smoke.ps1` | 3 |
| `scripts/smoke-service.ps1` | `powershell/qa/smoke/smoke-service.ps1` | 3 |
| `scripts/verify-botmode-kanban.ps1` | `powershell/qa/smoke/verify-botmode-kanban.ps1` | 3 |
| `scripts/lib/qa-source-scan.ps1` | `powershell/qa/lib/qa-source-scan.ps1` | 3 |

## Shared-module extraction list (the reusable core)

Each item below exists today in ≥2 files or should exist exactly once:

1. **Phoenix.Config** — endpoints/versions/target-dir loading (from `scripts/config.ps1`).
   Keep fail-closed behavior; add a drift test covering *all* endpoint keys.
2. **Phoenix.Console** — `Write-Step/Write-Ok/Write-Info/Write-Note/Write-Fail` (from `setup.ps1`, `dev-backend.ps1`).
3. **Phoenix.Process** — `Start-DetachedViaWmi` (from `start.ps1`, `dev-backend.ps1`),
   `Wait-PhoenixHealth` (from `setup.ps1`, `install.ps1`, `dev-web.ps1`, `deploy-production.ps1`),
   `Stop-BackendOnPort` (from `dev-backend.ps1`), `Test-PortListening` (from `setup.ps1`).
4. **Phoenix.Build** — `Resolve-PhoenixBuildTargetDir` (merge `scripts/config.ps1` TargetDir
   with `setup.ps1` `Resolve-BuildTargetDir` probing), one `Get-SafeJobCount`
   (setup's RAM formula; delete build-fast's copy), one sccache policy
   (probe-with-fallback *or* neutralize — decide once, delete the other policy).
5. **Phoenix.Repo** — `Resolve-PhoenixRepoSlug` + TEMP config bootstrap
   (from `install.ps1`, `install-surrealdb.ps1`; one candidate list).
6. **Phoenix.Frontend** — frozen bun install + build with one error contract
   (from `setup.ps1`, `package-windows.ps1`).
7. **Phoenix.Surreal** — executable resolution + version/layout probing + auth check +
   server start (from `setup.ps1`; consumed by install/backup/isolated-runtime successors).
   Backup must use the pinned version, never newest-directory guessing.
8. **Phoenix.Toml** — the single documented-subset TOML reader for PowerShell
   (replaces `setup.ps1` `Get-TomlString*` copies; anything outside the subset must throw).
9. **Phoenix.DotEnv** — `Get-DotEnvValue`/`Set-DotEnvValue` (from `setup.ps1`, BOM-safe write preserved).
10. **Phoenix.Qa** (in `qa/lib/`) — `Get-RelativePath` (guarded), `Resolve-Artifact`,
    `Get-PropertyValue`, shared gate regexes (completes the half-done `qa-source-scan.ps1` library).

## Migration waves

### Wave 0 — Census and safety net

- [ ] **Step 1:** Reference census: `rg` every current `.ps1` path/filename across repo,
  workflows, docs, Rust (`include_str!`), `setup.cmd`, Dockerfiles. Save the table.
- [ ] **Step 2:** Create `powershell/` skeleton (`README.md` index + subfolders) — no moves yet.
- [ ] **Step 3:** Parser-check harness: a `powershell/tests/Parse-All.Tests.ps1` that runs
  `[Parser]::ParseFile` over every `.ps1` and fails on error. Run it green on today's tree.
- [ ] **Commit:** `chore(powershell): scaffold the organized script tree`.

### Wave 1 — Shared config first (highest leverage)

- [ ] **Step 1:** Move `scripts/config.ps1` → `powershell/shared/Phoenix.Config.ps1`;
  leave a shim at `scripts/config.ps1` that dot-sources the new file.
- [ ] **Step 2:** Update every dot-source site (`setup.ps1`, `start.ps1`, `dev-backend.ps1`,
  `package-windows.ps1`, build/deploy/dev scripts) to the new path via the census list.
- [ ] **Step 3:** Verify: parse-all + `setup.ps1 -NoBuild -NoLaunch` dry paths that don't
  mutate the machine (or the closest documented dry mode per script).
- [ ] **Commit:** `refactor(powershell): move shared config to Phoenix.Config`.

### Wave 2 — Extract shared modules (no entry-point moves yet)

- [ ] **Step 1:** Create `Phoenix.Console`, `Phoenix.Process`, `Phoenix.Build`,
  `Phoenix.Repo`, `Phoenix.Frontend`, `Phoenix.Surreal`, `Phoenix.Toml`, `Phoenix.DotEnv`
  by *moving* function bodies out of `setup.ps1`/`dev-backend.ps1`/`start.ps1`/
  `package-windows.ps1`/`install*.ps1`; entry points dot-source them. One module per commit.
- [ ] **Step 2:** Per module: parse check + its `powershell/tests/<Module>.Tests.ps1` (plain assertions; fake clocks/paths for health-wait and target-dir logic).
- [ ] **Step 3:** Behavior must be identical: same console text shape, same env vars,
  same exit codes, same target-dir choice on this machine (print and compare before/after).

### Wave 3 — Tier 1 entry points (one at a time, lowest risk first)

Order: `start.ps1` → `dev-backend.ps1` → `package-windows.ps1` → `install-surrealdb.ps1`
→ `install.ps1` → `setup.ps1` (last; largest and most referenced).

Per file:
- [ ] **Step 1:** Move to `powershell/entrypoints/`; add root shim forwarding `@args`.
- [ ] **Step 2:** Update every reference found in the census (workflows, docs, `setup.cmd`, Rust if any).
- [ ] **Step 3:** Verify parse-all + the script's own dry/help path.
- [ ] **Commit:** `refactor(powershell): move <name> under entrypoints/` (shim included).

### Wave 4 — Tier 2 helpers and runtime

- [ ] **Step 1:** Move `build/*`, `dev/dev-web.ps1`, `runtime/*` (build-fast, build-production,
  deploy-production, install-rust-tools, generate-endpoint-env, backup-db, container-engine).
- [ ] **Step 2:** `tray.ps1`: move to `powershell/runtime/tray.ps1` **and** update the Rust
  `include_str!` path in `crates/hosts/phoenix-cli/src/server/tray.rs` in the same commit;
  verify with `cargo check -p phoenix-cli -j 1` when the lock is free.
- [ ] **Step 3:** Leave `scripts/<name>.ps1` shims forwarding to the new locations.
- [ ] **Commits:** `refactor(powershell): move build helpers`, `refactor(powershell): move runtime helpers`, `refactor(tray): embed the tray script from powershell/runtime`.

### Wave 5 — QA scripts

- [ ] **Step 1:** Move `qa/gates/*` and `qa/smoke/*`; update workflow references
  (`hardcode-check.yml`, `production-verification.yml`, `release.yml`) in the same wave.
- [ ] **Step 2:** Move `qa-source-scan.ps1` to `qa/lib/`; finish the planned helpers
  (`Get-RelativePath` guarded, `Resolve-Artifact`, `Get-PropertyValue`, shared regex block)
  and delete local copies in the gates.
- [ ] **Step 3:** Verify: parse-all + one gate's own self-test (`tests/qa-gates/gate_self_test.ps1` if present) + one real gate run.
- [ ] **Commits:** `refactor(powershell): move QA gates`, `refactor(qa): complete the shared source-scan library`.

### Wave 6 — Shim retirement and docs

- [ ] **Step 1:** After one release with shims live: reference census must show zero
  consumers of every old path except the shims themselves and historical docs.
- [ ] **Step 2:** Delete root and `scripts/*.ps1` shims; update README/tutorials to
  `.\powershell\entrypoints\<name>.ps1` commands.
- [ ] **Step 3:** `powershell/README.md` becomes the index: tier table, per-file purpose,
  module map, and "add a new script here" rules.
- [ ] **Commit:** `chore(powershell): retire compatibility shims`.

## Verification matrix

| Wave | Minimum evidence |
|---|---|
| 0 | Parser check green on today's tree; census table saved |
| 1 | Parse-all + one dry entry-point run through the new config path |
| 2 | Per-module tests green; before/after console + env behavior identical |
| 3 | Per-entry dry/help run; reference scan shows only shim + new path |
| 4 | `cargo check -p phoenix-cli -j 1` for the tray move; affected node tests |
| 5 | One real QA gate run green from its new path; workflow syntax valid |
| 6 | Zero old-path references outside history; full parse-all; service still starts via `com.phoenix.agent` |

## What explicitly does not move

- `setup.sh`, `install.sh`, `scripts/*.sh` — shell counterparts stay until a shell plan exists.
- `scripts/*.mjs` — the Node tooling tree stays; only `.ps1` consolidates here.
- Generated files (`config/generated/*`, QA report JSONs) — regenerated, never moved by hand.
- `phoenix.toml.example` and operator configuration — repo templates stay; live operator
  files are never touched by this plan.

## Definition of done

- `powershell/` contains every `.ps1` in the repo (parser check covers the whole tree).
- No `.ps1` remains in the repo root or `scripts/` except documented one-release shims,
  and those shims are deleted in Wave 6 with census evidence.
- Every shared concern exists exactly once in `powershell/shared/` (or `qa/lib/` for QA-only helpers).
- `powershell/README.md` lets a new engineer find any script's purpose and canonical home in under a minute.
