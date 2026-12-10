# 04 — Phase 1 Audit: Delivery / Release Readiness

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Scope (read-only):** `docs/**`, `.github/workflows/**`, `scripts/*.test.mjs`, `tests/**`, `deploy/**`,
`Cargo.toml`, `Cargo.lock`, `frontend/package.json` + `frontend/pnpm-lock.yaml`, `.gitignore`,
`config/qa/status.json`, `scripts/production-inventory.mjs`.
**Method:** Trail of Bits `open-sourcing`, `regression-hunt/*` and `variant-analysis` skills; evidence is
exact `file:line`. **Constraints honoured:** no `cargo` command run, no commit, no source modified, no
secret values printed. Tests were executed only where they read source or write to a temp directory.

## Executive summary (ranked)

1. **CI container job is broken** — `production-verification.yml:184` builds `-f Dockerfile.production`
   at the repo root; the file only exists as `deploy/Dockerfile.production`.
2. **Release readiness gap** — no root `LICENSE`, `README.md`, `SECURITY.md` or `CONTRIBUTING.md`;
   `Cargo.toml:192` declares MIT but no license text ships.
3. **Two blocking test files are red** — `production-build.test.mjs` 4/4 fail, `package-production.test.mjs`
   5/8 fail; both pre-existing path/fixture drift.
4. **No evidence of a full-history secrets scan** — the CI sweep is working-tree only.
5. **`config/qa/status.json` source state is stale** (old HEAD + 40+ now-committed "dirty" paths),
   although all six QA report hashes still match on-disk bytes.
6. **Release path is unguarded** — `release.yml` has no dependency on the verification workflow, no
   semver tags exist, and versions skew (`0.1.0` vs `2.1.0`).
7. **Coverage gaps** — model-config node test is in one workflow only; voice catalog and
   `config/schema/*.json` have no dedicated gate; doc-stub regeneration is unwired.
8. **Four inert helper families** (digest, walker, QA PowerShell parsers, CLI inline projection) remain
   duplicated with explicit "wiring pending" comments.

---

## 1. CI gate map

### 1.1 Workflows and jobs

| Workflow | Trigger | Job / runner | Blocking? |
|---|---|---|---|
| `.github/workflows/hardcode-check.yml` | PR, push `main`, dispatch (`:5-9`) | `hardcode-check` / `windows-latest`, 15 min (`:19-22`) | All steps blocking; `permissions: contents: read` (`:11-12`). No YAML `continue-on-error` anywhere — the phrase occurs only in comments (`:69,93`). |
| `.github/workflows/production-verification.yml` | PR, push `main`, dispatch (`:3-7`) | `verification` matrix `ubuntu-latest`+`windows-latest`, 90 min (`:21-28`); `windows-package` `needs: verification` (`:137-140`); `container-build` `needs: verification` (`:176-179`) | All steps blocking; `permissions: contents: read` (`:9-10`). |
| `.github/workflows/release.yml` | tag `v*`, dispatch (`:3-7`) | `build` 4-target matrix (`:13-31`); `windows-desktop-app` (`:89-91`) | All steps blocking; `permissions: contents: write` workflow-wide (`:9-10`). Upload steps additionally gated on `startsWith(github.ref,'refs/tags/v')` (`:85,127,153`). |

### 1.2 Gate → files → blocking

**hardcode-check.yml / hardcode-check**

| Lines | Gate | Files covered |
|---|---|---|
| `:28-38` | Read tool pins | `config/versions.json` |
| `:40-49` | HC-12 pin consistency | `config/versions.json` vs `frontend/package.json:6` |
| `:51-56` | `scripts/verify-hardcodes.ps1` | tracked source via `git grep` (`verify-hardcodes.ps1:24-33`), excludes `*.md` |
| `:58-63` | `scripts/check-endpoint-drift.ps1` | tracked topology/owner/version literals (`check-endpoint-drift.ps1:1-3,31-35`) |
| `:65-71` | `scripts/qa-plugin-format.ps1` | plugin IDs/routes/tools/service keys/health; `docs/PLUGIN_MIGRATIONS.md`, `docs/STATUS.md` (`qa-plugin-format.ps1:3-13`) |
| `:77-83` | `scripts/config-schema-check.mjs` | `config/qa/config-schema.json` + checked-in endpoint/owner/protocol/default config (`config-schema-check.mjs:1-12`) |
| `:85-98` | Model-config authority gate | `config/models.toml`, `config/providers.toml`, operator template, `config/generated/*`, `config/schema/*` secret scan (`check-model-config.mjs:316-322`), `config/spec/model-config-invariants.json`, `rules_generated.rs`, `tests/qa-gates/model-config.test.mjs` |
| `:100-111` | `pnpm install --frozen-lockfile` | `frontend/pnpm-lock.yaml` |
| `:113-117` | `tsc --noEmit` | `frontend/**` |

**production-verification.yml**

| Lines | Gate | Files / scope |
|---|---|---|
| `:42-50` | `generate-model-config.mjs --check` | I6 byte-reproducibility of `config/generated/*` |
| `:70-72` | `check-endpoint-drift.ps1` | same as hardcode-check (duplicate invocation) |
| `:74-80` | `qa-plugin-reachability.ps1` | `crates/**` registration→activate→consumer chain; emits `config/qa/plugin-reachability.json` (`qa-plugin-reachability.ps1:1-26`) |
| `:82-86` | `check-parity-drift.ps1` | parity mirror re-exports/stubs |
| `:88-94` | `qa-delete-gate.ps1 --check-all` | deletion candidates / migration packets |
| `:96-101` | `tests/qa-gates/gate_self_test.ps1` | negative controls proving the gates can fail |
| `:103-107` | `production-inventory.mjs` | six machine reports → `config/qa/status.json`, `docs/STATUS.md` (`:16-28,479-482`) |
| `:109-110` | 9 `scripts/*.test.mjs` files | packaging/verification contracts — **currently red** (§3) |
| `:111-114` | `cargo check/test --workspace --locked -j 1` | all workspace crates (not run in this audit) |
| `:115-117` | `pnpm verify` | frontend unit suites |
| `:118-133` | isolated binary build, dedicated Vite artifact, Playwright E2E | verification-runtime path, `frontend/.verification/*` |
| `:166-174` | `build-production.ps1 -Release` + artifact upload | Windows release package |
| `:182-184` | `docker build -f Dockerfile.production` | **wrong path** — see F1 |

**release.yml** — build/package/upload only (`:53-87`, `:116-159`); **no test or verification gate and no
`needs:` dependency** on `production-verification.yml`. The winget manifest checksum substitution
(`:126-149`) is the only release-integrity check.

### 1.3 Duplicated invocations

- `node scripts/generate-model-config.mjs --check` runs in **both** `hardcode-check.yml:96` and
  `production-verification.yml:50`. The latter explicitly documents the duplication and defers
  consolidation "pending proof of identical coverage" (`:46-49`).
- `scripts/check-endpoint-drift.ps1` runs in `hardcode-check.yml:63` and `production-verification.yml:72`;
  a third, `-ReportOnly`, call is nested in `verify-hardcodes.ps1:36` (triage only).
- Tool-version reading is repeated six times (`hardcode-check.yml:28-38`;
  `production-verification.yml:31-38,144-151`; `release.yml:36-43,94-101,143-151`); only the hardcode
  job asserts package.json/`versions.json` agreement (`:40-49`). A composite action would remove the
  copy-paste, but this is low risk because pins are read, not redefined.

### 1.4 Coverage gaps

- **`tests/qa-gates/model-config.test.mjs`** is invoked only at `hardcode-check.yml:98`. It is absent from
  `production-verification.yml`, so a `workflow_dispatch` of the heavyweight workflow (or a branch rule
  requiring only that workflow) never exercises the gate's positive/negative controls. The sibling
  commands `check-model-config.mjs`, `generate-model-rules.mjs --check` are likewise hardcode-only
  (`hardcode-check.yml:95-98`).
- **Voice catalog** — `config/catalogs/voice_models.json` is referenced only by
  `package-production.mjs:165` (copy into the package) and `phoenix-voice/src/lib.rs:19-43,321,354,872`
  (runtime load + unit test). No workflow step or `scripts/*.test.mjs` validates its schema, engine keys or
  prefix collisions; a known collision is recorded at
  `docs/LLM_MODEL_CONFIG_DUPLICATION_FULL_INVENTORY.md:211`. The model-config gate fixture copies only
  four authority files (`tests/qa-gates/model-config.test.mjs:28`) and excludes the voice catalog.
- **`config/schema/*.json`** (five files: `providers`, `operator`, `models`, `endpoints`, `user-theme`) —
  `config-schema-check.mjs:2` validates `config/qa/config-schema.json`, **not** these files;
  `check-model-config.mjs:321` only secret-scans them for I5. `phoenix-config/src/validate.rs:3-6` says
  `validate_endpoints_json` "mirrors" `config/schema/endpoints.schema.json`, but no drift test pins the
  two together. `user-theme.schema.json` is `include_str!`-embedded at
  `phoenix-tui-palette/src/palette/user_theme.rs:12` with no freshness gate. No script or workflow
  references `config/schema/` or `config/schemas/` (repo-wide grep: no matches outside those files).
- **Doc stubs** — `scripts/generate-doc-stubs.mjs` has no `--check` mode; it rewrites all six stubs
  unconditionally (`:70-95`), and no workflow invokes it. Drift in `docs/index.json` would not fail CI.
- **Release** — no semver tag exists and release jobs have no verification dependency (§2).

---

## 2. Release readiness

### License / front-door files
- `git ls-files` finds **no root `LICENSE`, `README.md`, `CONTRIBUTING.md` or `SECURITY.md`**; only
  `seed/README.md`, `config/qa/delete-gate/README.md`, `tests/…/fixtures/README.md` and two vendored
  `LICENSE` files under `phoenix-graph-engine/vendor/` exist. `Cargo.toml:192` declares `license = "MIT"`
  and `deny.toml:11-23` allows MIT, but no license text ships. `frontend/package.json:4` is
  `"private": true` with no `license` field. Per the open-sourcing skill this is a hard release blocker
  (no license means not open source).
- Positive: tool pins are single-sourced and agree (`config/versions.json:2-5`; `Cargo.toml:191` is an
  intentional lower MSRV floor, explained `:186-190`; `frontend/package.json:6,8-9`;
  `deploy/Dockerfile.production:3-4`).

### Secrets-history scan
- **Status: NOT PERFORMED / no evidence of a full-history scan.** `docs/REPO_HYGIENE.md:26-39` prescribes
  manual `git ls-files` / `git check-ignore` checks and says to rotate and purge if anything was ever
  committed (`:39`); `docs/REPO_HYGIENE.md:9` states `.env` holds a live provider key (value intentionally
  not reproduced). `seed/brain-templates/skills/repo-audit/SKILL.md:171` mentions `gitleaks detect
  --no-git --redact` as a template instruction, not as a recorded run. No gitleaks/trufflehog report
  artifact exists in `config/qa/` or `docs/`.
- The CI sweep `verify-hardcodes.ps1:24-33` uses `git grep` over the **working tree** (and excludes
  `*.md`), so it cannot establish history hygiene. Per the skill's Step 2, run a full-history scan with a
  dedicated tool in redact mode before publication; if any hit exists, recreate the repository privately
  rather than rewriting history. No values were read or printed in this audit.

### Documentation coherence
- `docs/index.json:4-64` lists exactly six historical documents; each corresponding stub carries the
  generated banner at line 1 and a pointer to its canonical anchor at line 10 and matching source hash at
  line 12. The canonical `docs/ARCHITECTURE.md:1-8` declares sections 1–13 normative and the appendices
  historical; all seven appendices are present (`:292`, `:368`, `:592`, `:678`, `:1662`, `:1818`, `:2205`)
  and the appendix hash index (`:268-276`) matches `docs/index.json` (spot-checked A at `:270`/index:13
  and F at `:275`/index:63). This is coherent.
- `docs/STATUS.md:1,5-6` is the generated roll-up and matches `config/qa/status.json:3-5`;
  `HONEST_STATUS.md:1` and `QA_FINDINGS.md:1` are explicitly labelled historical snapshots pointing to
  `docs/STATUS.md`. No conflicting live claim was found. `ARCHITECTURE.md:252` itself notes that three of
  six recorded QA hashes were stale in an earlier audit — consistent with the regeneration rule.
- Gap: `generate-doc-stubs.mjs` has no `--check` and no CI wiring (§1.4).

### `status.json` freshness
- Generated `2026-11-28T14:33:34.458Z` (`status.json:4`) at head `17133b8d…` (`:8`) with 40+ dirty paths
  (`:9-51`). Current HEAD is `cf9dcb5b…` (11 commits ahead, clean tree); the dirty paths were committed in
  those commits (`git diff 17133b8d..HEAD` touches the workflows, `status.json`, stubs and helpers).
- All six machine-report SHA-256 values (`:57-62`) **still match the current on-disk bytes** (verified by
  hashing each file), so the gate evidence is current; only `source_state` and `dirty_paths` are stale.
- The file is honest about its own limits: `verification` says "PARTIAL fallback generated without cargo
  metadata" (`:6`), `workspace_packages`/`rust_source_fingerprint`/`verification_input_fingerprint` are
  `null` (`:145-146`, `:54-55`), `production_ready: false` (`:160`) and seven release gates are listed as
  unverified (`:161-169`). Minimal fix: regenerate with cargo metadata available and add a CI diff check.

### Tag/release strategy and trusted publishing
- `release.yml:4-6` publishes on `v*`, `:84-87` / `:151-159` use `softprops/action-gh-release@v2`, and the
  winget manifest is generated with a real installer SHA-256 at `:126-149` (template placeholder
  `deploy/winget/itsPremkumar.Phoenix.yaml:15`).
- Only non-semver tags exist (`backup-main-before-openclaw-merge`, `pre-cleanup-baseline`,
  `pre-rebrand-baseline`). Version skew: `Cargo.toml:184` `0.1.0`, `frontend/package.json:3` `2.1.0`,
  winget `PackageVersion: 0.1.0` (`deploy/winget/itsPremkumar.Phoenix.yaml:3`). No semver `vX.Y.Z` tag,
  release notes or changelog.
- No crates.io/npm publish step exists, so OIDC trusted publishing is not currently applicable; the
  distribution channel is GitHub Releases plus a manually consumed winget manifest. There is no artifact
  signing or provenance attestation, and the publisher is a personal account (`Cargo.toml:193`
  `itsPremkumar/phoenix`), not an org-owned one.
- Workflow hardening: third-party actions are tag-pinned, not SHA-pinned (`:24`, `:73`, `:100` etc.;
  `dtolnay/rust-toolchain@master` at `release.yml:58`, `softprops/action-gh-release@v2` at `release.yml:84`).
  `.github/` contains only `workflows/` — no `dependabot.yml`. These are Medium findings under the
  open-sourcing skill's Step 6/7.

---

## 3. Test suite health

Executed with `node --test` (no cargo). Both named files are part of the blocking step at
`production-verification.yml:110`.

### `scripts/production-build.test.mjs` — 4/4 fail (pre-existing)

All four tests share one root cause: the test reads deployment files from the repository root, but they
live under `deploy/`.

| Test line | Failing read | Exact cause |
|---|---|---|
| `:10` | `:11` `Dockerfile.production` | `ENOENT …\Dockerfile.production` (also `:12` `Dockerfile`) |
| `:25` | `:29` `Dockerfile.production` | same ENOENT; `frontend/Dockerfile` at `:38` exists |
| `:44` | `:45` `.dockerignore` | ENOENT — actual file is `deploy/.dockerignore` |
| `:51` | `:52` `docker-compose.yml` | ENOENT — actual file is `deploy/docker-compose.yml` |

`deploy/Dockerfile.production`, `deploy/Dockerfile`, `deploy/.dockerignore`, `deploy/docker-compose.yml`
all exist. **Pre-existing:** deployment files were moved to `deploy/` in commit `976b3a74`, an ancestor of
`17133b8d`; `git ls-tree 17133b8d` shows no root Dockerfile/compose file. The one-line change in
`d4ed23a0` fixed only the profile read (`:59`, `config/…` → `deploy/…`), leaving the four broken reads.
Related: `packagingFingerprint` at `package-production.mjs:83-90` binds the same four root paths and
silently records `"absent"` for each (`:89`), so packaging provenance does not actually cover the
Docker/compose inputs.

### `scripts/package-production.test.mjs` — 5/8 fail (pre-existing)

The fixture (`:10-30`) creates only `config/phoenix.production.toml` (`:25`) and the packaging docs file
(`:26-27`), but `packageProduction` now copies six additional authorities:
`config/models.toml`, `config/providers.toml`, `config/generated/{model-catalog,model-pricing,catalog-manifest}.json`,
`config/operator/models.example.toml` and `config/catalogs/voice_models.json`
(`package-production.mjs:158-165`). All five happy-path tests die at the first copy:

- `:39` → `ENOENT …\config\models.toml` at `package-production.mjs:158`;
- `:62`, `:77` → same ENOENT;
- `:90`, `:99` → `assert.throws(..., /changed while packaging/)` fails because the thrown error is ENOENT,
  not the expected guard error.

Passing: `:32` (option validation), `:55` (stale/dist rejection), `:106` (launcher assertions).
**Pre-existing:** at `17133b8d` `package-production.mjs` already performed the config copies while the
fixture contained only `config/phoenix.production.toml`; commit `19340cc9` added the voice-catalog copy
but did not update the fixture.

### Full suite

The CI test command (`production-verification.yml:110`) also includes
`production-inventory.test.mjs`, `verification-runner.test.mjs`, `storage-architecture.test.mjs`,
`surrealdb-audit.test.mjs`, `frontend-artifact.test.mjs`, `isolated-runtime.test.mjs`,
`scripted-provider.test.mjs`, plus `tests/qa-gates/model-config.test.mjs`. A single-process sweep of that
set was launched; its aggregate result is recorded in the addendum below. **Coverage limit:** Rust and
Playwright results were not produced in this audit (no cargo; no browser run).

---

## 4. Variant scan — remaining duplicated helpers and wiring plan

The shared modules exist but are explicitly inert; each family below is a root cause with several
manifestations, exactly the variant-analysis pattern.

### 4.1 Digest helpers

Canonical: `scripts/lib/digest.mjs:13-15` (`sha256Hex`), `:18-41` (`fileDigest`, including the TOCTOU
guard copied from `production-inventory.mjs:127-150`). Already wired: `package-production.mjs:9`,
`model-config-projection.mjs:24`.

| Remaining duplicate | Exact line |
|---|---|
| Byte-identical `fileDigest` | `scripts/production-inventory.mjs:127-150` |
| Inline buffer hashes | `scripts/production-inventory.mjs:271`, `:308-309`, `:395` |
| Local `sha256Hex` | `scripts/generate-model-config.mjs:448-449` |
| Local `digest` | `scripts/frontend-artifact.mjs:9` (used `:44,60,77`) |
| Local uppercase `sha256` | `scripts/propose-live-config-patches.mjs:34` (used `:370,410,413`) |
| Inline manifest hash | `scripts/package-production.mjs:86-90` |

**Wiring plan:** import `sha256Hex`/`fileDigest` from `./lib/digest.mjs` at each site, delete the local
definitions; keep the uppercase contract in `propose-live-config-patches.mjs` as a thin
`sha256Hex(text).toUpperCase()` wrapper. Add one test hashing a fixed corpus through every call site and
asserting equality — required because these hashes are release-gate identities.

### 4.2 Directory walkers

Canonical: `scripts/lib/fs-walk.mjs:22-59` (frozen `ci-gate`, `inventory`, `qa-rust-scan` profiles),
`:144` `walkFiles`; contract documented at `:9-16`. Already wired: `check-model-config.mjs:32,87-91`
(thin wrapper preserving the former depth/order).

| Remaining local walker | Exact line | Profile to adopt |
|---|---|---|
| `files()` sorted recursive scan | `scripts/production-inventory.mjs:99-113` | `inventory` |
| `filesIn()` with symlink rejection + bounds | `scripts/frontend-artifact.mjs:29-48` | new `verification-artifact` profile |
| `packageFiles()` visitor | `scripts/package-production.mjs:49-58` | new `verification-artifact` profile |
| Test-only `sources()` | `scripts/storage-architecture.test.mjs:9-14` | `qa-rust-scan` (lowest priority) |
| `walk` helper | `scripts/surrealdb-audit.mjs:81` | `inventory` |
| `walk()` in exploratory script | `scripts/alpha_frontend_gap.mjs:16-20` | `ci-gate` or leave (non-gating) |
| Single-level `readdirSync` | `scripts/config-schema-check.mjs:225` | leave (not a recursive scan) |

**Wiring plan:** add the `verification-artifact` profile (sorted names, symlink reject, file/size bounds)
to `fs-walk.mjs`, then migrate the first five sites in one commit; preserve `readdir` order and depth
semantics per profile (`:9-16`) and compare generated fingerprints/hashes before and after.

### 4.3 QA PowerShell source parsers

Canonical: `scripts/lib/qa-source-scan.ps1:30-31` (compiled `cfg(test)` regex), `:36-41`
`Get-ProductionText`, `:45-66` `Get-BracedBlock`, `:71-92` `Get-ParenBlock`. The file says itself to be
inert with wiring pending (`:13-21`).

| Duplicate | Exact lines |
|---|---|
| `qa-plugin-format.ps1` | `:44-45` pattern/regex; `:54-57` `Get-ProductionText`; `:60-80` `Get-BracedBlock`; `:82+` `Get-ParenBlock` |
| `qa-plugin-reachability.ps1` | `:54-55` pattern/regex; `:57-60` `Get-ProductionText`; `:65-99` `Get-BracedBlock`; `:101+` `Get-ParenBlock` |

**Wiring plan:** dot-source `. (Join-Path $PSScriptRoot 'lib/qa-source-scan.ps1')` after each `param`
block, delete the local copies and `$testCodePattern`/`$testCodeRegex`, then run
`tests/qa-gates/gate_self_test.ps1` and compare `config/qa/plugin-format-ledger.json` and
`config/qa/plugin-reachability.json` SHA-256 values against `status.json:58-59` before accepting.

### 4.4 CLI inline projection

The Rust CLI still embeds a ~160-line JavaScript program:
`crates/hosts/phoenix-cli/src/commands/config/models.rs:321-482` (`PROJECT_SCRIPT`) invoked through
`node --input-type=module -e …` at `:490-497`. The real module
`scripts/model-config-projection.mjs:33-…` exports `project()` and has a CLI entry at `:214`; its header
(`:2-4`) declares the output byte-identical to the inline script. Repo-wide grep finds **no** reference to
`model-config-projection.mjs` from `models.rs` — wiring is pending.

**Wiring plan:** use the existing `script_path()` helper (already used for the generator at `models.rs:486`)
to locate `scripts/model-config-projection.mjs`, replace `-e PROJECT_SCRIPT` with
`node <script> <root> <generator> <mode>` (argument contract at `model-config-projection.mjs:5,33-44`),
delete the `PROJECT_SCRIPT` constant, and keep/extend the reuse test at `models.rs:1665` with a
byte-equality assertion against the old inline output.

### Coverage limits of the variant scan
- Only script/config files and Rust call-site text were inspected; no `cargo` build/test, so Rust-side
  claims are static, not behavioural.
- Byte-identity of the CLI projection replacement was not executed.
- Helper families were enumerated by grep over `scripts/`, `tests/` and the one CLI file; deeply nested
  Rust duplication is out of scope here (see the historical `docs/DUPLICATION_REMAINING_REPORT.md:93-118`).

---

## 5. Ranked findings, minimal fixes, confidence

| # | Finding | Minimal fix | Confidence |
|---|---|---|---|
| F1 | `production-verification.yml:184` builds a non-existent root `Dockerfile.production`; correct path is `deploy/Dockerfile.production` (`deploy/docker-compose.yml:10`). | Change `-f Dockerfile.production` → `-f deploy/Dockerfile.production`. Also fix `package-production.mjs:83-90` absent-path fallback. | High — file existence verified; compose uses correct path. |
| F2 | No root license/README/SECURITY/CONTRIBUTING; MIT declared only at `Cargo.toml:192`. | Add `LICENSE` (MIT text), root `README.md` (install/build/use/license), `SECURITY.md` (private reporting), `CONTRIBUTING.md`; add `license` to `frontend/package.json`. | High — verified via `git ls-files`. |
| F3 | `production-build.test.mjs` 4/4 and `package-production.test.mjs` 5/8 fail; both block `production-verification.yml:110`. | Rebase test reads to `deploy/`; extend package fixture with the six authority files at `package-production.mjs:158-165`. | High — tests executed; failures reproduced. |
| F4 | No full-history secrets scan evidence; CI sweep is working-tree only (`verify-hardcodes.ps1:24-33`). | Run gitleaks/trufflehog over full history in redact mode, store a sanitized report; if any hit, use a fresh repository (skill Step 2). | Medium-high — no artifact found; absence of evidence is not proof of clean history. |
| F5 | `status.json:8-51` records stale HEAD and 40+ now-committed dirty paths; `:54-55,145-146` null fingerprints. | Regenerate with `cargo metadata` available and add a CI diff check of regenerated artifacts. | High — HEAD/diff and hashes verified. |
| F6 | Release jobs have no verification dependency; no semver tags; version skew; tag-pinned actions; no Dependabot. | Make release `needs:` verification, cut a `vX.Y.Z` tag only after green CI, align `0.1.0`/`2.1.0`, pin actions to SHAs, add `.github/dependabot.yml`. | High for file facts; branch protection cannot be audited from files. |
| F7 | `model-config.test.mjs` only in hardcode-check; voice catalog and `config/schema/*.json` ungated; doc stubs unguarded. | Add the model-config node test to production-verification; add a voice-catalog/prefix gate; add a Rust drift test for `endpoints.schema.json`; add `generate-doc-stubs.mjs --check` to CI. | High for absence (repo-wide grep). |
| F8 | Four inert duplicate-helper families (§4). | Apply the per-family wiring plans; keep generated hashes byte-stable. | High — shared modules and "wiring pending" comments read directly. |
| F9 | Duplicated CI invocations (`generate-model-config --check` ×2, endpoint drift ×2). | Consolidate after documenting identical coverage (the comment at `production-verification.yml:46-49` already flags this). | High. |

**Confidence legend:** High = directly observed file content or reproduced test output; Medium = negative
evidence (no artifact found) or static-only claim.

**Coverage limits:** no `cargo` command was run; no PowerShell gates, Docker build or Playwright E2E were
executed; no secret values were read or printed; branch protection and repository settings are outside the
filesystem record; stub source-hash provenance was spot-checked (appendices A and F), not recomputed for
all six (pre-stub originals are no longer on disk).

### Addendum — full node-suite sweep

_(result to be appended when the single-process sweep of the ten test files completes)_
