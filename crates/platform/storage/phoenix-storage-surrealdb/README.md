# Phoenix SurrealDB storage

The central Phoenix persistence crate owns repository contracts, record types,
native SurrealQL implementations, connection settings, schema, and recovery.

## Source layout

- `contracts/`: repository interfaces and domain contracts.
- `records/`: persistence records.
- `repositories/`: native queries and transactions.
- `connection/`: shared engine/client lifecycle.
- `schema/`: canonical SurrealQL definitions.
- `backup/`: bounded verification and isolated restore.
- `support/`: shared codecs, export, and deterministic embedding helpers.
- `compat/`: transitional forwarding facade, not a second runtime.

Core/identity are lower-level domain dependencies. Configuration, memory, models,
MCP, API, CLI, agents, and workers depend on storage, never the other way around.
Services receive shared repositories instead of reopening a local datastore.

Architecture consolidation does not certify production parity. Required query,
ownership, transaction, upgrade, restart, and restore gates remain in
`docs/implementation/SURREALDB_PRODUCTION_READINESS.md`. Live data and backups
are never source-cleanup targets.
