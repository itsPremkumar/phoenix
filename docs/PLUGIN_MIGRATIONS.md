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
