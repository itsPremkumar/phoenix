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
- Entry points and QA scripts move in Waves 3–5 with root/`scripts/` shims.

## Verify

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File powershell\tests\Parse-All.Tests.ps1
```

## Rules

- Entrypoint filenames never change in the same commit that moves them.
- Shared modules have no side effects beyond definitions when dot-sourced.
- One implementation per shared concern; see the plan's extraction list.
