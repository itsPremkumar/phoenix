# Contributing to Phoenix

## Setup

```powershell
git clone https://github.com/itsPremkumar/phoenix
cd phoenix
./powershell/entrypoints/setup.ps1 -NoLaunch     # everything except the always-on service
```

Prerequisites and versions: [`config/versions.json`](../../config/versions.json)
(Rust 1.101.0 MSVC, Node 26 for Node test suites, Bun 1.5.0 for frontend tooling, SurrealDB 4.1.0).
`bash setup.sh` covers Git Bash/Linux.

## Ground rules

1. **No gate is weakened.** CI gates (`.github/workflows/*`) and their local
   scripts only gain checks; removals need signed delete-gate evidence via
   `powershell/qa/gates/qa-delete-gate.ps1` (canonical; `scripts/qa/qa-delete-gate.ps1` is a forwarding shim).
2. **No plugin surface is removed silently.** Any removed plugin ID, route,
   tool, service key or health endpoint needs a row in
   [`docs/PLUGIN_MIGRATIONS.md`](../PLUGIN_MIGRATIONS.md) naming the
   replacement and evidence.
3. **`docs/STATUS.md` is generated.** Regenerate with
   `node scripts/inventory/production-inventory.mjs`; never hand-edit it.
4. **Live operator config is read-only.** `phoenix.toml`, `.env`, `llm.yaml`,
   `.endpoints.env` are never modified by tooling. `llm.yaml` is accepted only
   by the explicitly enabled legacy importer and is absent from new setup;
   proposed patches go to `docs/PROPOSED_OPERATOR_PATCHES.md`.
5. **Never commit secrets.** Tracked env templates keep blank values only.
6. **Tests are never weakened to pass.** If a test premise is stale, update it
   to the canonical behavior and say so in the commit message.
7. TDD where a test can be written: watch it fail, fix minimally, watch it
   pass. Screenshot-level claims need the real runtime path — compile or unit
   tests alone are not runtime evidence.

## Verification before you push

```bash
cd frontend && bun install --frozen-lockfile && bun run verify && cd ..
node scripts/model-config/check-model-config.mjs
node scripts/docs/check-docs.mjs
node scripts/docs/generate-facts.mjs --check
node --test scripts/packaging/production-build.test.mjs scripts/packaging/package-production.test.mjs \
  scripts/inventory/production-inventory.test.mjs scripts/verification-runner.test.mjs \
  scripts/storage-architecture.test.mjs scripts/inventory/surrealdb-audit.test.mjs \
  scripts/packaging/frontend-artifact.test.mjs scripts/isolated-runtime.test.mjs \
  scripts/scripted-provider.test.mjs scripts/voice-catalog.test.mjs
powershell -File tests/qa-gates/gate_self_test.ps1
cargo check --workspace --locked -j 1
cargo nextest run --profile ci --workspace --locked -j 1   # same runner+profile as CI; prefix with a short CARGO_TARGET_DIR on Windows (C:\phx-t on this host; see README Prerequisites)
```

CI runs the verification job on Linux and Windows plus the browser-to-database
E2E, the Windows package build and the container build; `hardcode-check`
(model-config invariants, plugin-format) runs on Windows only.

## Versioning

The Phoenix product version is written in exactly one place:
`config/versions.json` (`phoenix`), next to the toolchain pins. To bump it:

1. Edit `phoenix` in `config/versions.json`.
2. Run `node scripts/version/sync-version.mjs`.
3. Commit the authority file and the manifests it rewrote.

Never edit a derived manifest by hand — `Cargo.toml`, `frontend/package.json`,
`frontend/src-tauri/tauri.conf.json`, `frontend/src-tauri/Cargo.toml`,
`apps/downloader/Cargo.toml`, the excluded `phoenix-workflow` manifest, and
`deploy/winget/itsPremkumar.Phoenix.yaml` are all written by that script.
Rust code reads the version through `env!("CARGO_PKG_VERSION")`; CI blocks a
reintroduced literal with `node scripts/version/sync-version.mjs --check`.

## Commits

Write real commit messages: what changed and why, in the imperative mood
(`fix(qa): ...`, `feat(storage): ...`). The history contains junk-message
commits ("hv", "kjjg") — do not add more; no history rewrite of shared main.

## Where things live

- Architecture: [`docs/ARCHITECTURE.md`](../ARCHITECTURE.md)
- Generated status: [`docs/STATUS.md`](../STATUS.md)
- Model-config invariants spec: `config/spec/model-config-invariants.json`
- Ports/endpoints: [`config/endpoints.json`](../../config/endpoints.json)
- Audit backlog: `docs/reviews/01-audit-config.md` through
  `docs/reviews/06-critical-review-2026-11-30.md`, execution plan
  `docs/reviews/05-production-ready-plan.md`
