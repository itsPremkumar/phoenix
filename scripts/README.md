# scripts/ index

JavaScript/Node helpers and PowerShell compatibility shims used by the build,
QA, packaging and release pipeline. This directory mirrors the domain layout of
[`powershell/`](../powershell/README.md): real implementations live in a domain
folder, and thin shims keep historical entry points working.

## Layout

```text
scripts/
├── README.md                     this index
├── lib/                          shared, dependency-free helpers
│   ├── digest.mjs                sha256Hex + TOCTOU-guarded fileDigest
│   ├── fs-walk.mjs               bounded repository walker with profiles
│   ├── model-rules.generated.mjs  generated JS twin of the Rust rule module
│   └── qa-source-scan.ps1        shim -> powershell/qa/lib/qa-source-scan.ps1
├── inventory/                    read-only source/persistence inventory
│   ├── production-inventory.mjs  entry: writes qa/status.json + docs/STATUS.md
│   ├── production-inventory.test.mjs
│   ├── surrealdb-audit.mjs        storage facade/schema audit
│   └── surrealdb-audit.test.mjs
├── model-config/                 model/provider authority pipeline
│   ├── model-config.mjs          entry: generate|check both generators in order
│   ├── model-config.test.mjs
│   ├── model-config-codes.test.mjs
│   ├── model-config-projection.mjs
│   ├── check-model-config.mjs    I1–I10 invariant gate
│   ├── generate-model-config.mjs strict TOML -> config/generated/*.json
│   ├── generate-model-config.test.mjs
│   ├── generate-model-rules.mjs  spec -> Rust + JS rule modules
│   └── generate-model-rules.test.mjs
├── packaging/                    production package staging
│   ├── package-production.mjs    entry: stage/verify a runtime package
│   ├── package-production.test.mjs
│   ├── frontend-artifact.mjs      receipted Vite verification artifacts
│   ├── frontend-artifact.test.mjs
│   └── production-build.test.mjs  source-contract guards for packaging
├── api/                          HTTP surface inventory
│   ├── endpoint-manifest.mjs     entry: axum route manifest
│   └── endpoint-manifest.test.mjs
├── integrity/                    ratchet/integrity baseline check
│   ├── check-integrity.mjs
│   ├── check-integrity.test.mjs
│   ├── integrity-baseline.json
│   └── pre-commit.ps1
├── qa/                           PowerShell shims -> powershell/qa/**
│   ├── qa-crud-smoke.ps1
│   ├── qa-delete-gate.ps1
│   ├── qa-mirror-manifest.ps1
│   ├── qa-plugin-format.ps1
│   ├── qa-plugin-reachability.ps1
│   ├── qa-surrealql-validate.ps1
│   ├── rust-bypass-check.mjs
│   ├── rust-bypass-check.test.mjs
│   └── rust-bypass-baseline.json
├── hooks/                        harness hooks (not reorganized)
├── <root>.mjs / <root>.ps1 / <root>.sh
│                                 not-yet-reorganized entries and one-release
│                                 compatibility shims (see below)
```

## Entry commands

| Purpose | Command |
|---|---|
| Model artifacts (generate or check) | `node scripts/model-config/model-config.mjs check` |
| Model invariant gate | `node scripts/model-config/check-model-config.mjs` |
| Generated JSON caches only | `node scripts/model-config/generate-model-config.mjs --check` |
| Rule modules only | `node scripts/model-config/generate-model-rules.mjs --check` |
| Production inventory + status | `node scripts/inventory/production-inventory.mjs [--no-cargo]` |
| Storage audit summary | `node scripts/inventory/surrealdb-audit.mjs --summary` |
| Endpoint manifest | `node scripts/api/endpoint-manifest.mjs [--write\|--check]` |
| Package a build | `node scripts/packaging/package-production.mjs --profile release --frontend-dist <dir>` |
| Verify a package | `node scripts/packaging/package-production.mjs --verify <dir>` |
| QA gates/smoke | `powershell -File scripts/qa/qa-<gate>.ps1` |

## Inventory and consumer map

Every file was classified as **entry**, **shim**, **generator**, **lib** or
**test**. Only the reorganized families are listed; the remaining root scripts
are unchanged. Root entries not listed here include `config-schema-check.mjs`,
`isolated-runtime.mjs`, `verify-production.mjs`, `scripted-provider.mjs`,
`sweep-*.mjs`, `verification-*.mjs`, `phoenix-dev-url.mjs` and the `*.sh`
helpers — see the directory listing.

| Family | Files | Classification | Consumers (canonical path) |
|---|---|---|---|
| inventory | `production-inventory.mjs` | entry | `.github/workflows/production-verification.yml`, `frontend/vite.config.ts`, `frontend/tests/support/rust-route-contract.mjs`, `scripts/verify-production.mjs`, `scripts/isolated-runtime.mjs`, `scripts/packaging/package-production.mjs`, `scripts/packaging/*.test.mjs`, `CONTRIBUTING.md`, `README.md` |
| inventory | `surrealdb-audit.mjs` | lib/entry | `scripts/inventory/production-inventory.mjs`, `scripts/api/endpoint-manifest.mjs`, `scripts/storage-architecture.test.mjs`, `frontend/tests/support/rust-route-contract.mjs` |
| inventory | `*.test.mjs` | test | `node --test` in CI and CONTRIBUTING |
| model-config | `model-config.mjs` | entry | `.github/workflows/hardcode-check.yml`, `scripts/model-config/model-config.test.mjs` |
| model-config | `generate-model-config.mjs`, `generate-model-rules.mjs` | generator | `model-config.mjs`, `check-model-config.mjs`, projection/tests, `.github/workflows/production-verification.yml`, `scripts/packaging/package-production.test.mjs` |
| model-config | `check-model-config.mjs` | entry/gate | `.github/workflows/hardcode-check.yml`, `tests/qa-gates/model-config.test.mjs` (through the shim), `scripts/model-config/model-config-codes.test.mjs` |
| model-config | `model-config-projection.mjs` | entry | `crates/hosts/phoenix-cli/src/commands/config/models.rs` names the generator path; no direct JS consumer |
| model-config | `*.test.mjs` | test | `node --test` |
| packaging | `package-production.mjs` | entry | `powershell/build/build-production.ps1`, its test |
| packaging | `frontend-artifact.mjs` | lib | `frontend/vite.config.ts`, `scripts/isolated-runtime.mjs`, `scripts/isolated-runtime.test.mjs`, `scripts/packaging/package-production.mjs` |
| packaging | `*.test.mjs` | test | `node --test`, `.github/workflows/production-verification.yml`, `powershell/build/build-production.ps1` |
| api | `endpoint-manifest.mjs` | entry/generator | `scripts/api/endpoint-manifest.test.mjs`; writes `qa/endpoint-manifest.json` |
| qa | `qa-*.ps1` | shim | `tests/qa-gates/gate_self_test.ps1`, `CONTRIBUTING.md`; targets `powershell/qa/**` |

## One-release compatibility shims

These root files only forward to the canonical implementations:

| Shim | Canonical home |
|---|---|
| `scripts/model-config.mjs` | `scripts/model-config/model-config.mjs` |
| `scripts/generate-model-config.mjs` | `scripts/model-config/generate-model-config.mjs` |
| `scripts/generate-model-rules.mjs` | `scripts/model-config/generate-model-rules.mjs` |
| `scripts/check-model-config.mjs` | `scripts/model-config/check-model-config.mjs` |
| `scripts/model-config-projection.mjs` | `scripts/model-config/model-config-projection.mjs` |
| `scripts/production-inventory.mjs` | `scripts/inventory/production-inventory.mjs` |
| `scripts/package-production.mjs` | `scripts/packaging/package-production.mjs` |
| `scripts/endpoint-manifest.mjs` | `scripts/api/endpoint-manifest.mjs` |

Module shims re-export the real module, so importers keep working; CLI shims
spawn the real entry point so its main guard still fires.

**Removal:** keep them for one release train, and only after all of the
following (today `tests/qa-gates/model-config.test.mjs` still imports the root
shims, so condition 1 is not yet met):

1. `rg 'scripts/(model-config|generate-model|check-model-config|production-inventory|package-production|endpoint-manifest)\.mjs'` finds no consumers outside historical docs.
2. Generated artifacts that embed the old path (`docs/STATUS.md`, `qa/*.json`,
   `config/generated/catalog-manifest.json`, the rules modules) are regenerated
   from the canonical scripts in the same change.
3. `node --test` still passes for `scripts/inventory`, `scripts/model-config`,
   `scripts/packaging` and `scripts/api`.

## Verification

```powershell
node --check <each moved .mjs>
node --test scripts/inventory/*.test.mjs
node --test scripts/model-config/*.test.mjs
node --test scripts/packaging/*.test.mjs scripts/api/*.test.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Parse-All.Tests.ps1
```

## Known stale references (intentional)

- Generated output still names legacy paths until the next data refresh:
  `docs/STATUS.md` / `qa/status.json` banner and generator, `qa/*.json`
  `checker` fields, `config/generated/catalog-manifest.json`, and the rule
  module headers. Regenerate after the shims are removed.
- Legacy-path comments remain in `scripts/lib/fs-walk.mjs`,
  `scripts/config-schema-check.mjs` and
  `crates/hosts/phoenix-cli/src/commands/config/models.rs`
  (`CHECK_SCRIPT`/`GENERATOR` still name root shim paths);
  `scripts/lib/qa-source-scan.ps1` is a shim to
  `powershell/qa/lib/qa-source-scan.ps1`.
- `node scripts/model-config/model-config.mjs check` and
  `node scripts/api/endpoint-manifest.mjs --check` outcomes were not re-run in
  the 2026-12-10 documentation pass; run both `--check` commands at
  regeneration time rather than relying on a recorded drift state.
