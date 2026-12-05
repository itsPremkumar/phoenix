# PowerShell scripts

One home for every Phoenix `.ps1` file. Plan:
`docs/superpowers/plans/2026-12-05-powershell-organization-plan.md`.

## Layout

| Folder | Tier | Contents |
|---|---|---|
| `entrypoints/` | 1 | Public commands (filenames unchanged): `setup.ps1`, `install.ps1`, `install-surrealdb.ps1`, `package-windows.ps1`, `start.ps1`, `dev-backend.ps1` |
| `shared/` | 1–2 | Reusable modules dot-sourced by entry points. `Phoenix.Config.ps1` is canonical today; the rest arrive in Wave 2 |
| `build/` | 2 | `build-fast.ps1`, `build-production.ps1`, `deploy-production.ps1`, `install-rust-tools.ps1`, `generate-endpoint-env.ps1` |
| `dev/` | 2 | `dev-web.ps1` |
| `runtime/` | 2 | `tray.ps1`, `backup-db.ps1`, `container-engine.ps1` |
| `qa/gates/` | 3 | Drift/format/reachability/delete gates |
| `qa/smoke/` | 3 | Runtime smoke tests |
| `qa/lib/` | 3 | Shared QA source-scan helpers |
| `tests/` | — | Plain-assertion module tests (`Parse-All.Tests.ps1`) |

## Status

- Wave 0/1 done: `scripts/config.ps1` moved to `shared/Phoenix.Config.ps1`;
  the old path remains as a forwarding shim.
- Wave 2 done: `shared/Phoenix.Console.ps1`, `Phoenix.Build.ps1`,
  `Phoenix.Process.ps1`, `Phoenix.Toml.ps1`, `Phoenix.DotEnv.ps1`,
  `Phoenix.Frontend.ps1`, `Phoenix.Repo.ps1`, and `Phoenix.Surreal.ps1`
  extracted; entry points dot-source them.
- Wave 3 done: all six Tier 1 entry points live in `entrypoints/`; root copies are
  forwarding shims (one release), and `setup.cmd` works through the `setup.ps1` shim.
- Wave 4 done: Tier 2 helpers live in `build/` (`build-fast.ps1`,
  `build-production.ps1`, `deploy-production.ps1`, `install-rust-tools.ps1`,
  `generate-endpoint-env.ps1`), `dev-web.ps1` in `dev/`, and `tray.ps1`,
  `backup-db.ps1`, `container-engine.ps1` in `runtime/`; `scripts/` copies are
  forwarding shims (one release), and the tray Rust host embeds
  `runtime/tray.ps1` via `include_str!`.
- Wave 5 next: QA scripts (already moved in `qa/` with shims).

## Verify

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File powershell\tests\Parse-All.Tests.ps1
```

## Rules

- Entrypoint filenames never change in the same commit that moves them.
- Shared modules have no side effects beyond definitions when dot-sourced.
- One implementation per shared concern; see the plan's extraction list.
