# Release process

## Version authority

The product version is written in exactly one place: `phoenix` in
`config/versions.json`. Derived manifests are generated, never hand-edited:

1. Edit `phoenix` in `config/versions.json`.
2. Run `node scripts/version/sync-version.mjs`.
3. Commit the authority file and every manifest it rewrote.

Derived files include `Cargo.toml`, `frontend/package.json`,
`frontend/src-tauri/tauri.conf.json`, `frontend/src-tauri/Cargo.toml`,
`apps/downloader/Cargo.toml`, the excluded `phoenix-workflow` manifest and
`deploy/winget/itsPremkumar.Phoenix.yaml`. Rust code reads the version via
`env!("CARGO_PKG_VERSION")`; CI blocks a reintroduced literal with
`sync-version.mjs --check`.

## Release workflow

`.github/workflows/release.yml` triggers on tags matching `v*` (and manual
dispatch):

- **build matrix**: Windows, Ubuntu, macOS arm64, macOS x64.
- Version check, frontend build, `cargo build --release --locked -p phoenix-cli`.
- Archive and upload to a GitHub release.
- **windows-desktop-app**: `package-windows.ps1` produces the desktop `.exe`
  and `.msi`, the downloader stub, and the winget manifest with SHA-256; the
  installer artifacts are uploaded.

## Pre-release checklist (recommended)

The release workflow does not itself run tests, lint or the security audit. Run
them before tagging:

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check --workspace --all-targets -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci --workspace --locked -j 1"
cargo test --workspace --doc --locked -j 1
cd frontend; bun run verify
```

Also confirm `docs/STATUS.md` is regenerated at the release commit and that no
open release gate is claimed as done.

## Packaging

- Production package: `scripts/packaging/package-production.mjs`; contents and
  install instructions: `docs/implementation/PRODUCTION_PACKAGING.md`.
- Windows installer/desktop: `powershell/entrypoints/package-windows.ps1`.
- Container: `deploy/Dockerfile.production` + `deploy/docker-compose.yml`
  (non-root, read-only, cap-drop, no-new-privileges).
- Winget manifest: `deploy/winget/itsPremkumar.Phoenix.yaml`.

## Installers

`install.sh` and `powershell/entrypoints/install.ps1` download release
artifacts. **Known gap:** they do not verify checksums. Until fixed, prefer
`setup.sh` / `setup.ps1`, which build from source, or verify the artifact
manually.

## Rollback

- Binaries: reinstall the previous release artifact.
- Database: restore from a verified backup
  (`phoenix restore` uses the staged-switch path; never overwrite the live
  store).
- Configuration: operator config is read-only to tooling; revert your own edits.

## Status

Not production-ready: `docs/STATUS.md` reports `production_ready: false` with
seven unverified release gates. A tag can build artifacts, but that is not a
claim of production readiness.

## Related documentation

- [`CONTRIBUTION_WORKFLOW.md`](CONTRIBUTION_WORKFLOW.md)
- [`TESTING.md`](TESTING.md)
- [`../implementation/PRODUCTION_PACKAGING.md`](../implementation/PRODUCTION_PACKAGING.md)
