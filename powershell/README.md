# PowerShell scripts

Canonical implementations for migrated PowerShell entry points, shared modules, build/dev/runtime helpers and QA gates live here. Forwarding shims remain at repo root and under `scripts/`; seed scripts stay in `seed/`. Plan:
`docs/superpowers/plans/2026-12-05-powershell-organization-plan.md`.

## Layout

| Folder | Tier | Contents |
|---|---|---|
| `entrypoints/` | 1 | Public commands (filenames unchanged): `setup.ps1`, `install.ps1`, `install-surrealdb.ps1`, `package-windows.ps1`, `start.ps1`, `dev-backend.ps1` |
| `shared/` | 1–2 | Reusable modules dot-sourced by entry points. `Phoenix.Config.ps1` is canonical; Wave 2 modules are `Phoenix.Console.ps1`, `Phoenix.Build.ps1`, `Phoenix.Process.ps1`, `Phoenix.Toml.ps1`, `Phoenix.DotEnv.ps1`, `Phoenix.Frontend.ps1`, `Phoenix.Repo.ps1`, `Phoenix.Surreal.ps1` (9 shared files total) |
| `build/` | 2 | `build-fast.ps1`, `build-production.ps1`, `clean-dev-artifacts.ps1`, `deploy-production.ps1`, `install-rust-tools.ps1`, `generate-endpoint-env.ps1`, plus `Enable-Cranelift.ps1`, `Enable-Nextest.ps1`, `Enable-RustOptimization.ps1`, `Enable-Sccache.ps1` |
| `dev/` | 2 | `dev-web.ps1` |
| `runtime/` | 2 | `tray.ps1`, `backup-db.ps1`, `container-engine.ps1` |
| `qa/gates/` | 3 | Drift (`check-endpoint-drift.ps1`, `check-parity-drift.ps1`), format (`check-rust-format.ps1`, `qa-plugin-format.ps1`), reachability (`qa-plugin-reachability.ps1`), delete (`qa-delete-gate.ps1`), mirror (`qa-mirror-manifest.ps1`), `qa-surrealql-validate.ps1`, `verify-hardcodes.ps1`, `verify-production.ps1` |
| `qa/smoke/` | 3 | `auth_smoke.ps1`, `qa-crud-smoke.ps1`, `smoke-service.ps1`, `verify-botmode-kanban.ps1` |
| `qa/lib/` | 3 | Shared QA source-scan helpers (`qa-source-scan.ps1`); see also `powershell/qa/surrealql-validate-allowlist.json` |
| `tests/` | — | Plain-assertion module tests (`Parse-All.Tests.ps1`, `Phoenix.*.Tests.ps1`), `Run-IsolatedDbTests.ps1`, `Test-RestoreDrill.ps1`, `TestStore.ps1` |

## Development and production runbook

Run commands from the repository root in PowerShell 7 on Windows. Use
`pwsh -NoProfile -File` for a separate process so a script's temporary
environment changes cannot leak into a developer shell. Check `$LASTEXITCODE`
after each command. Stop on failure. Run only one Cargo operation at a time,
including background builds and watchers.

### Install and use the push gate

Install the locked frontend tools once, then install the repository Git hooks:

```powershell
Push-Location frontend
bun install --frozen-lockfile
bunx lefthook install
Pop-Location
```

`git push` runs the frontend typecheck, typed lint and unit suite serially. The
Rust gate reads Git's pushed refs, checks the pushed commit in a temporary
worktree, formats changed Rust files, checks all workspace targets with
warnings denied, then tests the changed crate through the isolated SurrealDB
runner. Cargo and the isolated test store use shared slots so this gate will
wait briefly for another authorized run, then stop with a clear retry message.
Workspace manifest or lockfile changes expand the test scope to the workspace.
The architecture command prints its current findings but stays report-only
until its existing backlog reaches the gate's zero-finding threshold.
CI still runs the complete Rust, frontend, database and browser verification.

For a manual full frontend pass, run `bun run verify` from `frontend/`. The
backend check inside that command is one-shot and preserves its process exit
code; it does not start the development watcher.

### Development compiler cache

PowerShell 7.2+ on Windows uses sccache automatically for build-fast (including
-Release), dev-backend (check, test and serve) and the local dev-web build.
Each invocation restores the previous compiler environment in a finally block.
The production build and detached start keep their existing wrapper exclusions.
Direct Cargo, editor tasks and desktop development commands inherit the shell
environment. Run the following in the same shell before launching those tools.

```powershell
# Install only if missing
cargo install sccache --locked

# Enable for this shell and its children
& ./powershell/build/Enable-Sccache.ps1
sccache --show-stats
# Exercise real rustc with a temporary independent cache
pwsh -NoProfile -File powershell/tests/Test-Sccache.ps1
```

Set PHOENIX_SCCACHE to auto (default), required (fail on missing tool or
failed probe) or off (bypass the development wrapper). The explicit enable
command always requests required mode. Close the shell to undo session setup.
Auto warns on unavailable tools and runs Cargo once. Conflicting wrappers
must be resolved explicitly. A failed Cargo or test command is never replayed.
For Windows error 206 use a short writable Cargo target and retry with off.
The wrapper sets CARGO_INCREMENTAL=0 while caching. Linking, compiler queries
and some crate types can remain uncached. A Cargo fresh build can skip rustc
entirely. Compare Rust hits and misses, read/write errors and compilation
counts before and after the same workload. The isolated test expects two
misses and two hits across two versions of one library.

For an explicit local cache use Enable-Sccache.ps1 -CacheDir C:\phx-cache
-CacheSize 10G with a writable directory. Server settings take effect at
startup. On Windows a read-only default cache triggers a per-user temporary
phoenix-sccache directory, which may be reclaimed by disk cleanup. A custom
directory selects a stable local server port unless explicitly configured.
Set SCCACHE_SERVER_PORT to an available loopback port if Windows reserves
the selected one. Check the reported location and size in the enabled shell.
Do not stop a shared server or reset shared counters during other builds.
Use the explicit enable command to inspect the development server because
an unconfigured shell may report statistics for a different server.

### Cargo disk usage

Preview the dev/test artifact cleanup after all Cargo and rustc processes have
finished. The `dev` profile is the default; pass `-CargoProfile fast` to preview
the separate fast profile:

```powershell
pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1
pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1 -CargoProfile fast
```

The script asks Cargo for the effective target directory and runs `cargo clean`
in dry-run mode by default. Review the listed files before applying cleanup. If
the target is outside the checkout, the actual cleanup also requires an explicit
shared-target acknowledgement:

```powershell
pwsh -NoProfile -File powershell/build/clean-dev-artifacts.ps1 -Apply -AcknowledgeSharedTarget -Confirm:$false
```

With the default profile this removes generated dev/test artifacts from Cargo's
`debug` output directory. With `-CargoProfile fast`, it removes the separate
`fast` output directory. It does not remove source files or feature definitions;
the next build will need to compile the selected targets again. Do not run it
alongside a Cargo build, test, editor check, or watcher. The script also refuses
to clean a profile while an executable from that profile is running.

### 1. Verify the scripts

```powershell
pwsh -NoProfile -File powershell/tests/Run-PowerShellTests.ps1
node --test scripts/packaging/production-build.test.mjs scripts/packaging/package-production.test.mjs
```

The runner discovers the plain assertion suites, launches each in a fresh
shell and fails if any suite fails or none are discovered. The packaging
tests exercise source contracts and fixtures. Neither command deploys Phoenix.
Record any conditional checks that did not run separately.

### 2. Choose a build directory

Use a short, absolute directory you can write to. On the intended Windows
builder the operator-provisioned directory is `C:\phx-t`. An explicit
`build-fast.ps1 -TargetDir` wins, followed by `CARGO_TARGET_DIR`, then
`PHOENIX_TARGET_DIR`, then the configured temporary default. If the temp
path contains spaces, select an approved space-free directory first.
The shared helper checks writability with a unique file. Fix a denied
directory before starting Cargo. No automatic elevation is attempted.

```powershell
$env:CARGO_TARGET_DIR = 'C:\phx-t'
pwsh -NoProfile -File powershell/build/build-production.ps1 -PreflightOnly
```

Preflight checks the target and tool versions. It does not compile, validate
the full dependency cache, start a server or certify a release.

### 3. Develop

Choose one command per session. The backend watcher uses offline dependencies.
Bootstrap the locked dependencies on the authorized builder first.

| Task | Command from the repository root |
|---|---|
| One backend check | `pwsh -NoProfile -File dev-backend.ps1 -Once -Mode check -Crate phoenix-api` |
| Watch Rust changes | `pwsh -NoProfile -File dev-backend.ps1 -Mode check` |
| One isolated crate test | `pwsh -NoProfile -File dev-backend.ps1 -Once -Mode test -Crate phoenix-agent` |
| Build a debug CLI | `pwsh -NoProfile -File powershell/build/build-fast.ps1` |
| Watch and serve | `pwsh -NoProfile -File dev-backend.ps1 -Mode serve` |
| Start the web UI | `pwsh -NoProfile -File powershell/dev/dev-web.ps1` |
| Preview the detached release build | `pwsh -NoProfile -File start.ps1 -NoBuild` |

Use a dedicated development profile before starting a server. The backend
watcher now owns its child process and stops it on watcher exit. It refuses
to take over an occupied port. The UI can reuse a healthy running backend.
Stop the watcher before running another Cargo command. A detached build
launch receipt proves only process creation. Use the synchronous build
below for release evidence.

### 4. Test with isolated data

Use a disposable test account and the pinned external SurrealDB service.
The wrapper owns test store startup and cleanup. Set `PHOENIX_BIN` to the
candidate executable for a packaged smoke run. Otherwise these smoke scripts
use the debug CLI under the shared target. Run each command separately.

```powershell
./powershell/tests/Run-IsolatedDbTests.ps1 -Command './powershell/qa/smoke/auth_smoke.ps1'
./powershell/tests/Run-IsolatedDbTests.ps1 -Command './powershell/qa/smoke/verify-botmode-kanban.ps1'
./powershell/tests/Run-IsolatedDbTests.ps1 -Command './powershell/qa/smoke/smoke-service.ps1'
```

The service test deliberately interrupts its own supervisor child to check
recovery. The fixture uses a dedicated home and test database. Stale databases
are eligible for the existing age-based cleanup. The CRUD probe separately
requires an explicit isolated loopback `-Base`. It sends writes. Review its
manifest and verify ownership of the target before using it. Never use a
production endpoint or an operator's workspace.

### 5. Build and verify a release

```powershell
pwsh -NoProfile -File powershell/build/build-production.ps1 -Profile release
node scripts/packaging/package-production.mjs --verify $PackageDirectory
```

Set `$PackageDirectory` to the output directory printed by the build before
running the second command. The build uses a locked CLI build and a frozen
frontend install. Keep the output digest with the candidate revision and
independently approved release record. For a desktop installer, run
`pwsh -NoProfile -File package-windows.ps1` separately. Complete the strict
[repository gates](../AGENTS.md) and [profile checks](../PHOENIX_RELEASE_READINESS.md)
before promotion.

### 6. Rehearse an existing scheduled-service upgrade

This is a binary-only update for a running Windows task, not a first install.
It requires the installed task to use the expected executable and repository
working directory. The repository frontend must already match the release.
Supply the independently approved manifest digest. Never derive approval
from the candidate being checked.

```powershell
./powershell/build/deploy-production.ps1 -PackageDirectory $PackageDirectory -ManifestSha256 $ApprovedDigest -WhatIf
```

Preflight checks the manifest, files, frontend and task before service changes.
Only an authorized operator should proceed without `-WhatIf`. The upgrade
stages a sibling file, replaces the binary with a backup, then checks health,
readiness, liveness and task state. On a failed activation it attempts to
restore and recheck the previous binary. A stop timeout requires operator
inspection. Binary recovery does not reverse database migrations, frontend
changes or external effects. Rehearse the full rollback on staging.

## Organization history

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
