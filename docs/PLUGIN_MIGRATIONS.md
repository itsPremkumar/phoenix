# Plugin format migrations

Canonical rule (DUPLICATION_CONSOLIDATION_MASTER_PLAN.md sections 0 and 7): a
consolidated feature stays a plugin. Its ID, router, health check, tool names,
service keys and activation semantics survive; a deleted version becomes a thin
compatibility re-export. No plugin surface is removed silently.

`scripts/qa-plugin-format.ps1` snapshots the plugin surface into
`config/qa/plugin-format-ledger.json` and compares it to the previous ledger.
Every removed item must have a row in the register below, otherwise the gate
fails. The row must name the replacement or alias and the removal stage.

## Schema

| Column | Required | Meaning |
|---|---|---|
| Removed item | yes | Exact plugin ID, route path, tool name, service key or health endpoint that left the source snapshot |
| Kind | yes | `plugin_id`, `route`, `tool`, `service` or `health_endpoint` |
| Replacement / alias | yes | Canonical ID, alias route or re-export that preserves the wire/API surface |
| Stage | yes | Removal stage from the master plan (`S1`..`S5`) |
| Evidence | yes | Equivalence test, smoke result or route ledger reference |

Add one row per removed item. Use `->` in the Removed item cell to record an
old-to-new rename; the gate matches the left-hand side against the ledger.

## Migration register

| Removed item | Kind | Replacement / alias | Stage | Evidence |
|---|---|---|---|---|

_No migrations are registered yet. The table is intentionally empty._

## Mirror retirement notes (W3 / M1-M5)

A mirror under `tests/cfg` is retired only through the M1-M5 triage emitted by
`scripts/qa-mirror-manifest.ps1` into `config/qa/mirror-triage.json`. That file
carries a `staged_plan` with `status: PLAN_ONLY` and `deletions_executed: 0`.
Mirror rows are additive documentation: they do not change the plugin-surface
ledger gate, whose `Kind` values stay `plugin_id`, `route`, `tool`, `service` or
`health_endpoint`.

### Mirror-note schema

| Column | Required | Meaning |
|---|---|---|
| Mirror | yes | Exact `tests/cfg/...` path from `mirror-triage.json` |
| Triage class | yes | `M1` duplicate, `M2` unique/source-exists, `M3` unique/stale-source, `M4` zero tests, `M5` drift-allowlisted fixture |
| Replacement / coverage pointer | yes | Wired `[[test]]` target, source-inline test or canonical test that now covers the case |
| Stage | yes | Triage class plus master-plan stage, for example `M3/S3` |
| Evidence | yes | `mirror-triage.json` decision; for M4 the symbol-usage command output; for all classes a CI run of the wired target |
| Allowlist update | yes for M5 | Exact `scripts/check-endpoint-drift.ps1` allowlist entry kept/removed in the same PR; `n/a` for M1-M4 |

Rules for retirement rows:

1. **M1** - delete only when every test name from the mirror exists in a wired
   target; name that target in Replacement.
2. **M2** - add the exact `[[test]]` entry from `staged_plan.m2_test_targets`
   first, regenerate from the recorded header source, then re-run triage until
   the mirror is M1.
3. **M3** - port unique tests into source-inline tests, or retire the mirror and
   point to the canonical coverage.
4. **M4** - run `staged_plan.m4_symbol_check_commands`; delete only when there
   are zero call sites outside the mirror.
5. **M5** - keep the endpoint-drift allowlist entry; if the fixture is retired
   in the same PR, update `scripts/check-endpoint-drift.ps1` in that PR and
   record the new coverage pointer here.

### Mirror retirement register

| Mirror | Triage class | Replacement / coverage pointer | Stage | Evidence | Allowlist update |
|---|---|---|---|---|---|

_No mirror is retired in this change: the triage output is a staged plan, not a
deletion list._
