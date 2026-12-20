# Testing

## Strategy

Phoenix uses layered tests:

| Layer | Location | Runs in CI |
|---|---|---|
| Inline unit tests (`#[cfg(test)]`) | inside crates | yes (nextest) |
| Declared integration targets (`[[test]]`) | e.g. 63 in `phoenix-storage-surrealdb` | yes (nextest) |
| Undeclared integration files | `tests/integration/**`, `tests/crates/**` | **no** |
| Extracted cfg modules | `tests/cfg/**` | no |
| Archived test files | `tests/test-named-files/**` | no |
| Agent evals | `tests/agent-evals/**` | separate harness |
| QA gate self-tests | `tests/qa-gates/**` | yes |
| Frontend unit | `frontend/tests/unit/*.test.mjs` | yes |
| Frontend E2E | `frontend/tests/e2e` (Playwright) | yes |
| PowerShell module tests | `powershell/tests/**` | partly |

## Running the Rust suite

The database-backed suite requires the external test store:

```powershell
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci --workspace --locked -j 1"
```

The script starts a second SurrealDB on `127.0.0.1:18000`, stores data under
`%TEMP%\phoenix-test-store`, exports `PHOENIX_TEST_SURREAL_ENDPOINT`, and tears
everything down in a `finally` block. Tests fail hard when the endpoint is
missing rather than silently skipping.

Doctests:

```powershell
cargo test --workspace --doc --locked -j 1
```

The nextest profiles live in `.config/nextest.toml` (`default`: no fail-fast,
0 retries; `ci`: fail-fast).

## Frontend

```bash
cd frontend
bun install --frozen-lockfile
bun run typecheck      # tsc --noEmit, strict
bun run test           # node --test tests/unit/*.test.mjs
bun run test:e2e       # Playwright against an isolated runtime
bun run verify         # typecheck + unit suites
```

The Playwright harness boots an owned isolated runtime (fresh SurrealDB port,
real `phoenix-verification` binary, real Vite build, scripted model provider),
so E2E exercises the real API and store rather than mocks. Only 5 of 43 views
are smoke-tested.

## Writing tests

- Put unit tests next to the code (`#[cfg(test)]`) and integration tests in a
  declared `[[test]]` target.
- Cover error paths, not only happy paths.
- DB tests must use the isolated external service; never an embedded engine.
- Do not use `#[ignore]`, `--skip` or empty filters to get green.
- Prefer deterministic tests over timing sleeps.

## Known gaps (as of this audit)

- ~185 test files under `tests/` are not declared as Cargo targets, so they
  never compile or run (78 integration + 107 crate-level), including 37 storage
  DB tests and 50 TUI tests.
- `phoenix-fleet` has zero tests; `phoenix-workforce` has one.
- A duplicated stream test in `phoenix-agent-ai` has a stale assertion.
- Three of six recorded QA hashes were stale in a previous audit;
  `docs/STATUS.md` is the generated truth.

## Gate self-tests

`tests/qa-gates/gate_self_test.ps1` proves the QA gates can fail (negative
controls). Run it before trusting a gate change.
