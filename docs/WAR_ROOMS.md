# War rooms

## Runtime architecture

The HTTP handlers depend on `phoenix_storage::WarRoomRepository`. The SQLite
`Store` implements the same contract for compatibility, while the configured
SurrealDB runtime injects `SurrealWarRoomRepository`. SurrealDB records live in
`war_room` and `war_room_contribution`; the schema is defined both in the
Surreal schema bootstrap and migration `0074_war_rooms.up.surql`.

The repository currently stores war rooms under the installation-local owner
`local`, matching the existing local operator surface. It does not yet provide
per-account ownership. Contributions are ordered by round and creation time.
Adding a contribution and updating room state happen in one SurrealDB
transaction. Quorum uses the current round and one of `any`, `majority`,
`supermajority`, or `all`.

## Legacy data and rollback

When serving with SurrealDB, startup reads every legacy SQLite room and
contribution and imports missing rows into SurrealDB. Existing equal rows are
accepted; a same-ID record with different contents causes startup to fail so
data is not silently overwritten. SQLite source rows are retained. Repeated
startup retries are safe after partial import.

This is a one-way copy. New SurrealDB writes are not mirrored to SQLite, so
switching the configured engine back to SQLite will not show records created
after cutover. Before rollback, stop Phoenix and back up both the SQLite file
and the SurrealDB data directory. Migration `0074_war_rooms.down.surql` drops
the SurrealDB tables and therefore deletes those SurrealDB records; do not run
it as a rollback unless the SurrealDB data has been exported and verified.
There is no automated reverse export yet.

## Current gaps

- Ownership and authorization are installation-local, not user-scoped.
- Alpha's full strategy, agent dispatch, retry, and orchestration behavior has
  not been ported.
- Migration and adapter wiring are source-reviewed only. Build, database
  integration, and frontend-to-backend verification are pending.

## Relevant source

- `crates/phoenix-storage/src/war_rooms.rs`
- `crates/platform/storage/phoenix-storage-surrealdb/src/war_room_repository.rs`
- `crates/hosts/phoenix-api/src/routes/war_rooms.rs`
- `migrations/surreal/0074_war_rooms.up.surql`
- `migrations/surreal/0074_war_rooms.down.surql`
