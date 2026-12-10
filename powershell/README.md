# PowerShell scripts

Canonical implementations for migrated PowerShell entry points, shared modules, build/dev/runtime helpers and QA gates live here. Forwarding shims remain at repo root and under `scripts/`; seed scripts stay in `seed/`. Plan:
`docs/superpowers/plans/2026-12-05-powershell-organization-plan.md`.

## Layout

| Folder | Tier | Contents |
|---|---|---|
| `entrypoints/` | 1 | Public commands (filenames unchanged): `setup.ps1`, `install.ps1`, `install-surrealdb.ps1`, `package-windows.ps1`, `start.ps1`, `dev-backend.ps1` |
| `shared/` | 1–2 | Reusable modules dot-sourced by entry points. `Phoenix.Config.ps1` is canonical; Wave 2 modules are `Phoenix.Console.ps1`, `Phoenix.Build.ps1`, `Phoenix.Process.ps1`, `Phoenix.Toml.ps1`, `Phoenix.DotEnv.ps1`, `Phoenix.Frontend.ps1`, `Phoenix.Repo.ps1`, `Phoenix.Surreal.ps1` (9 shared files total) |
| `build/` | 2 | `build-fast.ps1`, `build-production.ps1`, `deploy-production.ps1`, `install-rust-tools.ps1`, `generate-endpoint-env.ps1`, plus `Enable-Cranelift.ps1`, `Enable-Nextest.ps1`, `Enable-RustOptimization.ps1`, `Enable-Sccache.ps1` |
| `dev/` | 2 | `dev-web.ps1` |
| `runtime/` | 2 | `tray.ps1`, `backup-db.ps1`, `container-engine.ps1` |
| `qa/gates/` | 3 | Drift (`check-endpoint-drift.ps1`, `check-parity-drift.ps1`), format (`check-rust-format.ps1`, `qa-plugin-format.ps1`), reachability (`qa-plugin-reachability.ps1`), delete (`qa-delete-gate.ps1`), mirror (`qa-mirror-manifest.ps1`), `qa-surrealql-validate.ps1`, `verify-hardcodes.ps1`, `verify-production.ps1` |
| `qa/smoke/` | 3 | `auth_smoke.ps1`, `qa-crud-smoke.ps1`, `smoke-service.ps1`, `verify-botmode-kanban.ps1` |
| `qa/lib/` | 3 | Shared QA source-scan helpers (`qa-source-scan.ps1`); see also `powershell/qa/surrealql-validate-allowlist.json` |
| `tests/` | — | Plain-assertion module tests (`Parse-All.Tests.ps1`, `Phoenix.*.Tests.ps1`), `Run-IsolatedDbTests.ps1`, `Test-RestoreDrill.ps1`, `TestStore.ps1` |

## Status

- Wave 0/1 done: `scripts/config.ps1` moved to `shared/Phoenix.Config.ps1`;
  the old path remains as a forwarding shim.
- Wave 2 done: `shared/Phoenix.Console.ps1`, `Phoenix.Build.ps1`,
  `Phoenix.Process.ps1`, `Phoenix.Toml.ps1`, `Phoenix.DotEnv.ps1`,
  `Phoenix.Frontend.ps1`, `Phoenix.Repo.ps1`, and `Phoenix.Surreal.ps1`
  extracted; entry points dot-source the subsets they need (e.g. `setup.ps1`
  dot-sources 7 of them; `install.ps1`/`install-surrealdb.ps1` load
  `Phoenix.Repo.ps1`/`Phoenix.Config.ps1` via their resolver).
- Wave 3 done: all six Tier 1 entry points live in `entrypoints/`; root copies are
  forwarding shims, and `setup.cmd` works through the `setup.ps1` shim.
- Wave 4 done: Tier 2 helpers live in `build/` (`build-fast.ps1`,
  `build-production.ps1`, `deploy-production.ps1`, `install-rust-tools.ps1`,
  `generate-endpoint-env.ps1`), `dev-web.ps1` in `dev/`, and `tray.ps1`,
  `backup-db.ps1`, `container-engine.ps1` in `runtime/`; `scripts/` copies are
  forwarding shims, and the tray Rust host embeds
  `runtime/tray.ps1` via `include_str!`. The 4 `Enable-*.ps1` build helpers
  also live in `build/` and have no `scripts/` shims.
- Wave 5 substantially done: QA gates/smoke/lib are canonical under `qa/` with
  `scripts/` forwarding shims; remaining work is shim retirement.

## Verify

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File powershell\tests\Parse-All.Tests.ps1
```

## Rules

- Entrypoint filenames never change in the same commit that moves them.
- Shared modules export definitions only, apart from the script-scoped variables `Phoenix.Config.ps1` intentionally sets (`$script:RepoRoot`, `$script:EndpointsPath`, `$script:TargetDir`).
- One implementation per shared concern; see the plan's extraction list.
