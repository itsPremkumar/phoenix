# SQLite → SurrealDB replacement plan

Complete, ordered plan to remove every `rusqlite`/SQLite path from Phoenix and
leave SurrealDB as the only storage engine. Grounded in the verified inventory
of SQLite code locations.

## Inventory (what exists)

| # | Location | Size | Built? | Owner |
|---|---|---|---|---|
| 1 | `phoenix-evolution` `src/skill_evolution/registry.rs` | ~324 lines | yes | product |
| 2 | `phoenix-evolution` `Cargo.toml:23` (`rusqlite` dep) | — | yes | product |
| 3 | `phoenix-swarm` `src/storage/sqlite.rs` | ~1100 lines | yes, feature-gated | product |
| 4 | `phoenix-swarm` `src/error.rs` `Sql` variant + `storage/mod.rs` wiring | small | yes | product |
| 5 | `phoenix-swarm` `Cargo.toml` (`rusqlite` optional + `sqlite` feature) | — | yes | product |
| 6 | `phoenix-brain-agent` (goal, memory, vector, session, `opencrabs.db`) | large | **no** (not a workspace member) | experimental |

## Phases

### Phase 1 — Evolution skill registry → SurrealDB (in progress)
- Rewrite `skill_evolution/registry.rs` against the SurrealDB local engine
  (`SurrealRepositories` + `SurrealEngine::query_with`), same public API
  (`open`, `create_run`, `insert_candidate`, `approve`, ...), collections
  `evolution_runs` / `evolution_candidates`.
- Drop `rusqlite` from `phoenix-evolution/Cargo.toml`.
- Verify: `cargo check -p phoenix-evolution`, `cargo test -p phoenix-evolution`.
- Gate: no `rusqlite` anywhere in `phoenix-evolution`.

### Phase 2 — Swarm: SurrealDB by default (done, pending commit)
- `default = ["surrealdb", "server"]` (SQLite stays opt-in, unbuilt by default).
- Verify: `cargo check -p phoenix-swarm` (with default features) — green.

### Phase 3 — Swarm: remove the SQLite backend entirely (decision required)
- Delete `src/storage/sqlite.rs`, the `Sql` error variant, the `sqlite`
  feature, the `open_sqlite` factory, and the module wiring.
- Confirm nothing enables `--features sqlite` (grep workspace).
- Verify: `cargo check -p phoenix-swarm -p phoenix-swarms`, full `cargo test
  -p phoenix-swarm`.
- Note: this is the deletion you earlier asked to restore; it is the natural
  end state of "everything SurrealDB", but it is gated on your explicit OK.

### Phase 4 — brain-agent (experimental, not built)
- Option A (recommended): leave as-is; it is not in the workspace, so it adds
  nothing to builds. Document as "experimental, still SQLite, not built".
- Option B: migrate its memory/goal/session stores to SurrealDB (larger
  effort; only worth it if the crate becomes a product path).
- Option C: remove the crate from the repo if it is abandoned.

### Phase 5 — Workspace-level cleanup
- When Phases 1–3 land, remove `rusqlite` from the workspace `Cargo.toml`
  if nothing else references it.
- Update `docs/ADVANCED_LIGHTWEIGHT_STACK.md` to mark SQLite as fully removed.
- Full verification: `cargo check` on touched crates, `cargo test -p
  phoenix-evolution -p phoenix-swarm`, frontend suite unaffected.

## Acceptance gates (all must hold)
1. `rg "rusqlite" crates` returns only the opt-in brain-agent (or nothing).
2. `cargo check -p phoenix-evolution -p phoenix-swarm` green.
3. `cargo test -p phoenix-evolution -p phoenix-swarm` green.
4. No behavior change in existing SurrealDB paths (regression tests pass).
5. No Cargo workspace member lists `rusqlite` after Phase 3.

## Data migration note
- Dev/test data: the stores are fresh (SurrealDB memory/local); no migration
  needed.
- Production SQLite files (if any exist) would need a one-time export/import
  into SurrealDB; Phoenix's current product path does not ship a production
  SQLite store, so no migration script is planned unless one exists.
