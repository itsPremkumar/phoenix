# Hardcoding remediation design

**Date:** 2026-12-12
**Status:** Approved approach (A: targeted production fixes), full scope
**Plan:** `docs/superpowers/plans/2026-12-12-hardcoding-remediation.md`

## Intent and why

A full-tree audit found hardcoded ports, model ids, timeouts, limits and path
literals spread across Rust crates, scripts and the frontend. Most are
legitimate named constants in their owning module (AGENTS.md requires exactly
that for stable domain constants), but a small set is genuine drift: a
production port fallback that bypasses the ports authority, a duplicated
context-limit constant, `.phoenix` path literals repeated across crates, and
gate findings in test fixtures, a seed script and a vendored asset. The goal is
to remove the real drift, keep the intentional constants, and leave the
repo's own hardcode gate clean.

## Goals

- Every port/host value in shipped code resolves through the existing
  authority (`config/endpoints.json` -> `phoenix_config::ports`).
- One definition of each shared default (no duplicated `DEFAULT_CONTEXT_LIMIT`).
- The `.phoenix` project-directory name comes from one constant where the
  crate already depends on its owner.
- `powershell/qa/gates/check-endpoint-drift.ps1` reports **clean**.
- All touched crates pass `cargo check`, `cargo clippy -- -D warnings` and
  their test suites.

## Non-goals

- No restructuring of named `MAX_*`/timeout constants: they are already
  AGENTS.md-compliant named constants in owning modules.
- No new configuration fields for values that have no operator use today
  (speculative config is itself a policy violation).

## Anti-goals

- Weakening the gate by allowlisting whole directories or new literals
  without review.
- Editing tests to pass by relaxing assertions.
- Touching operator-owned files (`phoenix.toml`, `.env`, `operator.toml`) -
  they are read-only to tooling; a patch is proposed in the report instead.

## Constraints

- External SurrealDB only; no embedded storage feature may be added.
- No `#[allow]`, no `unsafe`, no skipped tests (AGENTS.md strict rules).
- One Cargo command at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`.

## Approaches considered

1. **A - Gate-driven targeted fixes (chosen).** Fix the genuine production
   drift and the gate findings; document every intentional literal as
   out of scope. Small reviewable diffs, each independently verifiable.
2. **B - Full centralization.** Move every timeout/limit/model id into typed
   config. Rejected: it rewrites stable domain constants, risks behavior
   changes, and violates the "no speculative refactors" rule.
3. **C - Gate-only cleanup.** Allowlist the findings. Rejected: it would leave
   `store.rs` falling back to port 8000 and the duplicated context limit.

## Decided details

- `store.rs` `loopback_bind` uses `phoenix_config::ports::surreal_port()`.
- `models_dev.rs` imports `crate::model::DEFAULT_CONTEXT_LIMIT`.
- `.phoenix` literals are replaced with
  `phoenix_config::model_config::locator::PROJECT_DIR` in crates that already
  depend on `phoenix-config` (phoenix-cli, phoenix-supervisor,
  phoenix-host-composition).
- `seed/scripts/seed-messages-demo.mjs` reads `config/endpoints.json`.
- `Phoenix.Surreal.Tests.ps1` uses the already-defined `$surrealAuthority`.
- `gate_self_test.ps1` reads the pinned SurrealDB version from
  `config/versions.json`.
- Reviewed allowlist entries are exact `(file, literal)` pairs for the two
  owner-scope fixtures, and one exact file for the vendored
  `mermaid.min.js`.
- Frontend UI timings move to `frontend/src/lib/ui-timings.ts` (separable
  task; can be dropped without affecting the rest).

## Explicitly out of scope (with justification)

- Named `MAX_*`, retry, timeout and limit constants in owning modules -
  AGENTS.md-compliant.
- Provider adapter defaults: `OLLAMA_HOST`, `AZURE_FOUNDRY_KNOWN_MODELS`,
  OAuth redirect URIs/authorize URLs, `A2A_URL`, `TYPESAFE_DEFAULT_HOST`,
  `DEFAULT_REDIRECT_URL`, `DEFAULT_BASE_URL` of the faux provider.
- `onboard.rs` `KNOWN_PROVIDERS`: a wizard candidate table already overlaid
  from the runtime provider authority; the authority has no default-model
  field (documented in code).
- `ports.rs`/`endpoints.ts` fallbacks and `install.sh` fallbacks: documented
  last-resort defaults, checked by the gate against `config/endpoints.json`.
- `deploy/phoenix.production.toml`: a reference config; ports in a config file
  are the point.
- `.phoenix/recipes` in `phoenix-api-evolution`: the crate has no
  `phoenix-config` dependency and adding one for a single literal is not
  warranted.
- `apps/desktop` probe fallbacks: reviewed and allowlisted by the gate.
- Test-fixture localhost URLs across Rust/PowerShell tests.
- `phoenix.toml` (gitignored operator file): a patch is proposed, not applied.

## What is left to the builder

Task ordering, exact test names and the verification commands are fixed in
the plan. The builder chooses local variable names and import style to match
each file.
