# Development vs Production Separation Plan (enhanced)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: adopted · Created: 2026-12-06 · Owner: engineering

Goal: one documented split between the developer workspace and the shipped product.
Development keeps every tool; production ships only what runs. Nothing is deleted from
the repo to achieve this - the separation is expressed through Cargo profiles, feature
sets, and the packaging allowlist.

## 1. What the codebase says today (read 2026-12-06)

- `crates/hosts/phoenix-cli/Cargo.toml`: `default = ["code-mode", "computer", "multimodal"]`.
  The manifest comment states these source modules are **not yet fully cfg-gated**, so
  turning them off breaks compilation (tracked as PA-10). A lean production profile is
  therefore blocked until that gating work finishes.
- `.cargo/config.toml`: dev and test profiles use `debug = 0, incremental = true`;
  `RUST_MIN_STACK = 67108864` is required for SurrealDB parser tests.
- `scripts/package-production.mjs` already stages only runtime material:
  binary, verified frontend dist, `config/models.toml`, `config/providers.toml`,
  `config/generated/{model-catalog,model-pricing,catalog-manifest}.json`,
  `config/operator/models.example.toml`, `config/catalogs/voice_models.json`,
  launcher and build manifest. Launchers set `PHOENIX_FRONTEND_DIR` to the packaged dist.
- Tests, dev-dependencies, benches and examples never compile into `cargo build`
  binaries; `#[cfg(test)]` code is excluded by construction.

## 2. Definitions

| Profile | Purpose | Features | Profile |
|---|---|---|---|
| `dev` | edit/compile loop | all defaults | `debug=0`, incremental on |
| `test` | unit/integration | all | `debug=0`, incremental on |
| `server` | headless deployment | lean: only features the deployment uses | release |
| `desktop` | interactive app | interactive defaults | release |
| `release` | shipped binary | per product (server or desktop) | LTO thin, codegen-units 1, strip |

## 3. Prerequisite: finish cfg-gating (PA-10)

Until `cargo check -p phoenix-cli --no-default-features` compiles, the lean profile is a
fiction. Gating work, one subsystem at a time, each with its own gate:

```powershell
cargo check -p phoenix-cli --no-default-features -j 1
cargo check -p phoenix-cli --no-default-features --features code-mode -j 1
cargo check -p phoenix-cli --no-default-features --features computer -j 1
cargo check -p phoenix-cli --no-default-features --features multimodal -j 1
```

Rules: source modules behind `#[cfg(feature = ...)]`; route registration behind the same cfg;
tests for a gated subsystem live behind the feature too; never delete a feature - only isolate it.

## 4. Development-only inventory (never in the shipped package)

| Item | Why dev-only | Enforcement |
|---|---|---|
| `target/` (incl. `C:\phx-t`) | build artifacts | packaging allowlist |
| sccache/cranelift/nextest/flamegraph/tokio-console | developer tooling | never a dependency of the shipped binary |
| Test store scripts + temp data | isolated DB for tests | not staged |
| `seed/` data + import script | demo data, now opt-in | not staged |
| Test-only binaries, benches, examples, docs | not runtime | allowlist |
| node_modules / frontend toolchain | build-time only | only `frontend/dist` ships |
| QA ledgers, audits, plans | repository documentation | allowlist |
| Dev launcher scripts (`dev-*.ps1`, task XML backups) | operator/dev helpers | allowlist |
| Surplus installed binaries | one install home only | deploy checklist |

Runtime material that **must** ship: the binary, frontend dist, config authorities
(models, providers, voice), generated caches at their reader paths, operator example,
launcher, manifest, and the schema migrations embedded in the binary.

## 5. Build pipelines

**Development loop**
```powershell
. powershell/build/Enable-Sccache.ps1      # optional cache
. powershell/build/Enable-Cranelift.ps1     # optional faster debug codegen (nightly)
cargo check -p <crate> -j 1                 # fast feedback
cargo nextest run -p <crate>
node --test tests/unit/*.test.mjs           # frontend
```

**Production build (release, LLVM)**
```powershell
cargo build -p phoenix-cli --release --locked -j 1
bun --cwd frontend run build
node scripts/package-production.mjs --frontend-dist frontend/dist
node scripts/production-build.test.mjs      # manifest/profile checks
```
No cranelift, no sccache in the release artifact; `strip`, thin LTO and codegen-units 1.

## 6. Installer layout (Windows)

```
%LOCALAPPDATA%\Programs\Phoenix\
  phoenix.exe
  frontend\dist\...
  config\models.toml  providers.toml  catalogs\voice_models.json
  config\generated\model-catalog.json  model-pricing.json  catalog-manifest.json
  config\operator\models.example.toml
  phoenix.toml.example  deploy\phoenix.production.toml
  launch.ps1            # sets PHOENIX_FRONTEND_DIR
  build-manifest.json
```

## 7. Verification matrix

| Check | Command | Gate |
|---|---|---|
| dev profile compiles | `cargo check --workspace -j 1` | pass |
| full tests | `cargo nextest run --workspace` | pass |
| lean profile compiles | `cargo check -p phoenix-cli --no-default-features [-features ...]` | pass (after PA-10) |
| production package builds | `cargo build -p phoenix-cli --release -j 1` + package script | manifest verified |
| packaged app starts | run launcher, probe `/api/live`, `/api/ready`, `/api/health` | all 200 |
| frontend assets | `GET /` + hashed JS/CSS | 200, hashes match |
| no dev leakage | inspect package tree against §4 | zero leaks |
| DB migrations | start on external DB | schema_version matches |

## 8. Risks

| Risk | Mitigation |
|---|---|
| Lean profile untested/bit-rotted | CI builds and starts it before any release |
| Feature gating breaks a hidden path | per-feature `cargo check` + full suite in dev profile |
| Production ships a stale manifest | `--check` mode in the release pipeline |
| Two install homes/binaries | deploy checklist asserts one |

## 9. Sequenced tasks

1. PA-10 gating: compile `--no-default-features`, then each subsystem feature (gated on the Cargo queue).
2. Server/desktop feature matrices documented in the root manifest comments.
3. Release pipeline script (`powershell/build/Build-Production.ps1`): build, package, verify manifest, smoke start.
4. Installer tree test asserting §6 contents and §4 absence.
5. Live matrix on the lean binary.
6. Retire duplicate launchers/binaries; document the single install home.

## Definition of done

Both profiles build from one source; the production package contains exactly §6; the lean
profile starts and passes the live matrix; the dev tooling never appears in the package; and
every feature remains reachable in at least one profile.
