# SurrealDB query pattern review

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


- **Date:** 2026-12-06
- **Scope:** `crates/platform/storage/**/src` repositories, `crates/hosts/phoenix-api*/src` routes, and every `db.query(` / `SELECT` call site under those trees. Repository-wide call sites were sampled where a pattern crossed crate boundaries.
- **Method:** read-only source analysis. No `cargo` run, no datastore queried, no source edited. Query call sites were extracted with a script, normalized, cross-referenced against `DEFINE INDEX` statements in `config/migrations/*.surql` (plus index definitions embedded in Rust), and the highest-signal sites were verified by reading the surrounding code.
- **Cost disclaimer:** no EXPLAIN / benchmark was run, so every latency or row-count claim is marked **unmeasured**. Structural facts (missing `LIMIT`, query inside a loop, no matching index, missing timeout) are measured from source and cited.

## Summary counts

| # | Class | Count | Basis |
|---|-------|-------|-------|
| 1 | `SELECT *` / unbounded reads | **423** `SELECT *` call sites out of 832 `SELECT`s; **231** `SELECT` call sites without `LIMIT` (53 point reads by `$id`/`record_id`, **178** list/lookup/scan candidates) | script over 1,145 `.query*()` call sites in scope; per-query strings are heuristic (a following string literal can leak into the extracted SQL) |
| 2 | N+1 (query per item in a loop) | **20** loop bodies issue **2+ queries per iteration**; 55 loops issue at least one. Worst: `core.rs:968` claim loop (14 queries/iteration), `core.rs:1182` lease recovery (8), `core.rs:2080` run recovery (6) | brace/loop parser over source, manually verified on the top loops |
| 3 | Missing pagination on list paths | **≥25** storage list queries return unbounded sets; **3 API endpoints verified** to expose them without SQL pagination (`/api/scheduled-tasks`, `/api/skills`, `/api/control/worktrees/{scope}`) | repository reads + route reads |
| 4 | Repeated identical query in one request | **3 verified** patterns (claim loop repeats bot/goal/swarm reads per candidate; thread fork re-reads the same thread once per message; `queue_scheduled_job_now` reads the job twice) | rest is **unmeasured** without request tracing |
| 5 | Query not using an index | **8** table/query mismatches documented. Worst: `run` has **0** secondary indexes across **21** query sites; `thread` has only `session_name UNIQUE` across 11 sites | query filter fields vs `DEFINE INDEX` inventory |
| 6 | Transaction misuse | **36** `BEGIN TRANSACTION` sites; **2** extra `SELECT`s issued after `COMMIT`; **3** blind `UPDATE $id CONTENT` writes; **3** loops inside long transactions | source scan + manual reads |
| 7 | Connection handling | **1** shared `Db` handle per engine (good); **0** per-request clients; **1** systemic gap: no per-query timeout; open retries bounded (20 remote / 6 local) | `connection/mod.rs` |
| 8 | Unbounded growth / `count()` on hot paths | **80** `count()` call sites; **12** aggregations on hot or growing paths documented | script + manual reads |
| 9 | Realtime | **5** production `.live()` call sites; **1** LIVE subscription opened per SSE connection; **2** whole-table subscriptions filtered client-side | `live_hub.rs`, `realtime.rs` |

## Ranked findings (top 25)

### 1. `run` table has no secondary indexes at all
- **Class:** 5 (indexes), 8 (growth)
- **Evidence:** `config/migrations/0004_core.surql:459` defines `run` fields, but there is no `DEFINE INDEX ... ON run`. 21 query sites filter it: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/run_repository.rs:209,239,256,269,278,434,482`; `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:2018,2031,2072,2377,2943,2988`; `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs:957`; `crates/platform/storage/phoenix-storage-memory-records/src/repositories/memory.rs:3400`; `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/usage_repository.rs:220`; `crates/platform/storage/phoenix-storage-core-repos/src/repositories/task_dispatch.rs:143`; `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs:987`.
- **Why:** every run listing, thread-run lookup, parent-run walk, per-agent usage rollup and recovery scan is a full table scan of the fastest-growing table in the system. Cost: **unmeasured** (depends on run count).
- **Fix:**
  ```surql
  DEFINE INDEX IF NOT EXISTS run_owner_created ON TABLE run FIELDS owner_id, created_at;
  DEFINE INDEX IF NOT EXISTS run_thread_created ON TABLE run FIELDS thread_id, created_at;
  DEFINE INDEX IF NOT EXISTS run_parent ON TABLE run FIELDS parent_run_id, created_at;
  DEFINE INDEX IF NOT EXISTS run_state_updated ON TABLE run FIELDS state, updated_at;
  DEFINE INDEX IF NOT EXISTS run_record_id ON TABLE run FIELDS record_id UNIQUE;
  ```

### 2. Claim loop: 14 queries per candidate inside one long transaction
- **Class:** 2 (N+1), 4 (repeats), 6 (long transaction), 8 (`count()`)
- **Evidence:** `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:939-1040`. Inside `transaction(...)`, for each of up to 64 candidates (`:962-967`) it runs: goal read `:973`, goal running-task check `:985`, bot limit read `:1000`, bot running count `:1007`, swarm limit read `:1016`, swarm running count `:1023`, dependency read `:1032`, then more per-candidate work. `count()` at `:955`, `:1008`, `:1024`.
- **Why:** O(candidates) round trips while holding write locks; identical bot/goal/swarm rows are re-read for every candidate sharing them. Cost: **unmeasured**.
- **Fix:** prefetch before the loop with batched statements:
  ```surql
  -- one row per bot/goal/swarm instead of one query per candidate
  SELECT assigned_bot, count() AS running FROM task
  WHERE owner_id = $owner AND assigned_bot IN $bots AND state = 'running'
    AND lease_expires > time::now() GROUP BY assigned_bot;
  ```
  resolve bot/swarm limits with a single `WHERE id IN $ids`; keep only the claim UPDATE inside the transaction.

### 3. Thread fork: one transaction (and one thread re-read) per copied message
- **Class:** 2 (N+1), 4 (repeats), 6 (transaction)
- **Evidence:** `crates/platform/storage/phoenix-storage-company-repos/src/repositories/conversation.rs:586-625` loops over messages and calls `append_message_for_owner`; that function opens its own transaction and re-reads the same thread row every time: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:1713-1745` (`SELECT * FROM $id WHERE owner_id = $owner` at `:1727`).
- **Why:** forking a 5,000-message thread performs 5,000 transactions and 5,000 identical thread reads; failure handling issues deletes per message too. Cost: **unmeasured**.
- **Fix:** one transaction: verify the thread once, then `INSERT INTO message $copied_messages;` (array of prepared records) and a single thread-history update.

### 4. `thread` table only has `session_name UNIQUE`
- **Class:** 5 (indexes)
- **Evidence:** `config/migrations/0004_core.surql:38`. Queries filter `thread` by owner/record: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:1644,1657,1672,1727`; `crates/platform/storage/phoenix-storage-company-repos/src/repositories/conversation.rs:367,379,427,463`.
- **Why:** the thread list (`core.rs:1672`, `WHERE owner_id ORDER BY created_at LIMIT/START`) is a full scan + sort before pagination. Cost: **unmeasured**.
- **Fix:** `DEFINE INDEX thread_owner_created ON TABLE thread FIELDS owner_id, created_at; DEFINE INDEX thread_record_id ON TABLE thread FIELDS record_id UNIQUE;`

### 5. Interrupted-run recovery: 6 queries per run, including 3 aggregates
- **Class:** 2 (N+1), 8 (`count()`)
- **Evidence:** `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:2080-2166`. Per run: approval count `:2086`, user-message count `:2106`, task-link count `:2117`, run update `:2146`, approval expire `:2157`, tool-invocation update `:2166`.
- **Why:** recovery of N interrupted runs costs 6N round trips. Cost: **unmeasured**.
- **Fix:** collect run ids, then one aggregate per table:
  ```surql
  SELECT run_id, count() AS approvals FROM approval WHERE run_id IN $runs AND state IN ['pending','approved'] GROUP BY run_id;
  ```
  plus set-based `UPDATE ... WHERE run_id IN $runs`.

### 6. Scheduled-job list is fetched in full, then paginated in memory
- **Class:** 3 (missing pagination)
- **Evidence:** route `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs:118-128` calls `repository.list_scheduled_jobs()` and only then `.take(limited)`; repository `crates/platform/storage/phoenix-storage-work-repos/src/repositories/scheduled_repository.rs:178` (owner) and `:186` (global) have no `LIMIT`.
- **Why:** every request reads every scheduled job; `limit` does not reduce datastore work. Cost: **unmeasured**.
- **Fix:** add `LIMIT $limit START $offset` to both statements and pass the route's limit/offset through.

### 7. Skills page: four unbounded full-table reads per request; single-skill lookup reads the whole usage table
- **Class:** 1 (unbounded), 3 (pagination)
- **Evidence:** `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs:199-214` calls `list_skills`, `list_skill_tiers`, `list_skill_usage`, `list_pinned_skills`; storage: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/skill_repository.rs:186,299,376,420`. `get_skill` at `skills.rs:276-282` loads all usage rows to find one.
- **Why:** request cost grows with the entire skill catalogue and usage history. Cost: **unmeasured**.
- **Fix:** add `WHERE skill_name = $name LIMIT 1` for the single lookup; paginate the catalogue and return tiers/usage/pins joined in one query.

### 8. Worktree lists are unbounded and unindexed
- **Class:** 1, 3, 5
- **Evidence:** `crates/platform/storage/phoenix-storage-work-repos/src/repositories/worktree.rs:362` (worktrees by scope), `:377` (changes by worktree), `:292` (changes by owner+worktree); route `crates/hosts/phoenix-api-execution/src/execution/control_plane.rs:517-522`. Indexes are only `record_id UNIQUE` (`config/migrations/0016_artifact.surql:129,138`).
- **Why:** no limit and no matching index; cost grows with worktree history. Cost: **unmeasured**.
- **Fix:** `DEFINE INDEX worktree_owner_scope ON TABLE worktree FIELDS owner_id, scope_id, created_at; DEFINE INDEX worktree_change_owner_wt ON TABLE worktree_change FIELDS owner_id, worktree_id, path;` and add limit/offset params.

### 9. `count()` aggregations inside claim and dispatch paths
- **Class:** 8
- **Evidence:** `core.rs:955`, `:1008`, `:1024`, `:1208`; `crates/platform/storage/phoenix-storage-core-repos/src/repositories/task_dispatch.rs:503,559,594,617`.
- **Why:** each claim attempt counts running tasks globally, per bot and per swarm; these run per candidate/per lease recovery. `task` has `(owner_id, state, updated_at)` and `(owner_id, board_id)` indexes, but `assigned_bot` and `lease_expires` are not indexed. Cost: **unmeasured**.
- **Fix:** maintain a running-count field (or `count()` once per transaction and adjust in memory per candidate); add `task_owner_bot_state ON task FIELDS owner_id, assigned_bot, state` if counts stay query-based.

### 10. `SELECT *` on hot records (423 sites)
- **Class:** 1
- **Evidence:** e.g. `core.rs:962` (up to 64 full task rows with extra aliases), `run_repository.rs:209,239,256,434,482` (full run rows including `input`/`output`), `crates/platform/storage/phoenix-storage-company-repos/src/repositories/conversation.rs:517,542` (full message rows for a whole thread).
- **Why:** `run.input/output` and message parts can be large; the list endpoints only need small fields. Cost: **unmeasured** but payload-bound.
- **Fix:** project only the fields the row DTO needs; keep `SELECT *` for single-record detail reads.

### 11. Approval queries by owner/run do not match the only approval index
- **Class:** 5
- **Evidence:** `config/migrations/0004_core.surql:1063` defines `approval_pending ON approval FIELDS state, created_at`. Queries: `core.rs:4365,4431,4449,4463,4595`, count at `:2086`.
- **Why:** `WHERE owner_id = $owner AND run_id = $run` cannot use `(state, created_at)` as a prefix. Cost: **unmeasured**.
- **Fix:** `DEFINE INDEX approval_owner_run ON TABLE approval FIELDS owner_id, run_id, state;`

### 12. `scheduled_run` scans for `status = 'running'`
- **Class:** 5
- **Evidence:** `config/migrations/0004_core.surql:314-317` only defines `(job_id, scheduled_instant) UNIQUE` and `(job_id, started_at)`. Queries: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/scheduled_repository.rs:283,522,534`.
- **Why:** every due-job claim and stale-run sweep scans all runs. Cost: **unmeasured**.
- **Fix:** `DEFINE INDEX scheduled_run_status ON TABLE scheduled_run FIELDS status, started_at;`

### 13. Peer pairing list filters on unindexed state/paired_at
- **Class:** 5
- **Evidence:** `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/peer_repository.rs:971` (`WHERE owner_id AND state='paired' ORDER BY paired_at`); indexes are `(owner_id, record_id) UNIQUE` and `(owner_id, inbound_token_hash)` (`config/migrations/0001_base.surql:116-117`).
- **Why:** state/paired_at are residual filters over every pairing of the owner. Cost: **unmeasured**.
- **Fix:** `DEFINE INDEX phoenix_peer_pairing_owner_state ON TABLE phoenix_peer_pairing FIELDS owner_id, state, paired_at;`

### 14. Delegation routes by thread are unindexed
- **Class:** 5
- **Evidence:** `crates/platform/storage/phoenix-storage-swarm-repos/src/delegation_repository.rs:226`; only `delegation_route_owner_run` exists (`config/migrations/0022_delegation.surql:22`).
- **Fix:** `DEFINE INDEX delegation_route_owner_thread ON TABLE delegation_route FIELDS owner_id, thread_id;`

### 15. `skill_proposal` optional filters defeat the composite index
- **Class:** 5
- **Evidence:** `crates/platform/storage/phoenix-storage-work-repos/src/repositories/skill_repository.rs:334`: `WHERE ($skill = NONE OR skill_name = $skill) AND ($state = NONE OR state = $state) ORDER BY created_at DESC`. Index: `skill_proposal_skill_state_created` (`config/migrations/0007_skill.surql:40`).
- **Why:** the `NONE OR ...` form prevents prefix use when a filter is absent. Cost: **unmeasured**.
- **Fix:** build the WHERE clause dynamically (only include supplied filters) and add a `created_at`-leading index for the unfiltered list, plus a `LIMIT`.

### 16. `count(auth_user)` on the setup path
- **Class:** 8
- **Evidence:** `crates/platform/storage/phoenix-storage-governance-repos/src/repositories/identity.rs:210` via `crates/hosts/phoenix-api-kernel/src/auth.rs:325-327`.
- **Why:** a full-table aggregate on every `needs_setup` call (setup screen / initialization). Small table today, but unbounded by design. Cost: **unmeasured**.
- **Fix:** cache the bootstrap flag or `SELECT VALUE id FROM auth_user LIMIT 1`.

### 17. Per-bot usage rollup runs a subquery over unindexed `run`
- **Class:** 5, 8
- **Evidence:** `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs:957`: `usage_record ... WHERE run_id IN (SELECT VALUE record_id FROM run WHERE owner_id = $owner AND agent_id = $bot_id) GROUP ALL`.
- **Why:** combines the unindexed `run` scan with an aggregate over usage. Cost: **unmeasured**.
- **Fix:** index `run (owner_id, agent_id)` (finding 1) or denormalize `agent_id` onto `usage_record`.

### 18. Memory stats: several counts with a nested subquery
- **Class:** 8
- **Evidence:** `crates/platform/storage/phoenix-storage-memory-records/src/repositories/memory.rs:3424-3436` (state counts, vector count with `record_id IN (SELECT ...)`, conflict count).
- **Why:** stats endpoints pay multiple full aggregates; the nested vector count is the heaviest. Cost: **unmeasured**.
- **Fix:** one `GROUP BY` per table and approximate/periodic counters for the vector count.

### 19. Extra `SELECT` after `COMMIT` in the same statement
- **Class:** 6
- **Evidence:** `crates/platform/storage/phoenix-storage-core-repos/src/repositories/swarm_repository.rs:956` (`... COMMIT TRANSACTION; SELECT * FROM swarm ...`); `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/file_intents.rs:214` (`COMMIT; SELECT * FROM file_write_intent_resolution ...`).
- **Why:** the transaction already has the row; the trailing read is an extra round trip and can observe a newer state than the committed write. Cost: **measured structurally** (2 statements where 1 suffices).
- **Fix:** return the row from the transaction (`RETURN AFTER` / `LET $x = ...`) and consume that result.

### 20. Blind `UPDATE $id CONTENT $record` without owner/version guard
- **Class:** 6 (optimistic locking)
- **Evidence:** `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs:1807` (`update_transaction`), also `:836`; `crates/platform/storage/phoenix-storage-work-repos/src/repositories/automation.rs:68` has an owner guard but no version guard.
- **Why:** the record was read earlier, then written wholesale; a concurrent writer's changes are lost unless the datastore's write-write conflict detection catches it. Whether it does is **unmeasured** here.
- **Fix:** add `WHERE owner_id = $owner AND updated_at = $expected` (or a `version` field) and treat an empty result as a retryable conflict.

### 21. No per-query timeout in the engine
- **Class:** 7
- **Evidence:** `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:1185-1200` (`query`), `:1226-1243` (`query_with`), `:1246-1268` (`query_with_at`), `:1270-1294` (`execute*`) await the SDK with no `tokio::time::timeout`. Only health checks (`:1531-1547`) and LIVE open (`phoenix-storage-live/src/live_hub.rs:19`) are bounded.
- **Why:** a wedged datastore or a long claim transaction can pin an API request indefinitely. Cost: **unmeasured**.
- **Fix:** wrap each query in a configurable timeout (e.g. 30s normal, higher for migrations/backup) and map expiry to a retryable `SurrealError`.

### 22. One LIVE SELECT per SSE connection to the ticket stream
- **Class:** 9
- **Evidence:** `crates/plugins/proactive/phoenix-superagent/src/realtime.rs:233-237` (`ticket_event_stream` opens `db.select(TICKET_TABLE).live()` per call); caller `crates/plugins/proactive/phoenix-superagent/src/api/routes.rs:643`.
- **Why:** N browser tabs = N live subscriptions on the same table, each receiving every row change and filtering workspace client-side. The shared hub (`shared live hub` in `live_hub.rs`) exists but is not used here. Cost: **unmeasured**.
- **Fix:** back the SSE stream with `SharedTableLiveHub::subscribe(...)` so one upstream LIVE SELECT feeds all connections.

### 23. Whole-table LIVE subscriptions filtered client-side
- **Class:** 9
- **Evidence:** `crates/platform/storage/phoenix-storage-live/src/live_hub.rs:240-244` subscribes to the entire table and `:109-137` filters owner/scope per subscriber; `realtime.rs:176,184` opens two whole-table subscriptions and `:220` filters workspace.
- **Why:** every subscriber receives every owner's events over the broadcast channel; memory and CPU fan-out grow with total table churn, and owner isolation is enforced after delivery rather than by the datastore. Cost: **unmeasured**.
- **Fix:** if SurrealDB supports it in this version, open the LIVE SELECT with a server-side `WHERE owner_id = $owner` per hub (one hub per owner), or at least document the fan-out bound.

### 24. Whole-thread message and thread-side tables read without limit
- **Class:** 1, 3
- **Evidence:** `crates/platform/storage/phoenix-storage-company-repos/src/repositories/conversation.rs:517` and `:542` (all messages), plus `:701,883,938,1009,1084,1105,1159,1218` (thread state/artifacts/feedback/uploads/agent messages/suggestions/scheduled tasks/roster).
- **Why:** long-lived threads grow without bound; every read materializes the full history. Cost: **unmeasured**.
- **Fix:** keyset pagination (`created_at, id` cursor + `LIMIT`) and projections; the core message reader already does this at `core.rs:1816`.

### 25. Auth user and token lists are unbounded
- **Class:** 1, 3
- **Evidence:** `crates/platform/storage/phoenix-storage-governance-repos/src/repositories/identity.rs:222` (`SELECT * FROM auth_user ORDER BY created_at`) and `:398` (`personal_access_token WHERE user_id ORDER BY created_at`); API `crates/hosts/phoenix-api-core/src/core/auth.rs:355-361`.
- **Why:** admin endpoints return everything; token list grows per user. Cost: **unmeasured**.
- **Fix:** add `LIMIT/START` and a `(user_id, created_at)` index for tokens (existing `user_id` index is a prefix match, but ordering still sorts).

## Also observed (not ranked)

- **Double read in one request:** `scheduled_repository.rs:251` calls `get_scheduled_job` and then re-reads the same record inside the transaction at `:261`. Fold into one transaction read.
- **Unbounded workspace entity scan:** `graph_repository.rs:413` (`SELECT * FROM graph_entity WHERE owner_id AND workspace`); the unique index `(owner_id, workspace, entity_id)` covers the filter but there is no limit. Cost: unmeasured.
- **Graph counts:** `graph_repository.rs:898` counts all live relations for a workspace on each call (unmeasured).
- **Company documents:** `company_os.rs:146` lists every document for an owner with no limit.
- **Mod rules:** `mod_repository.rs:158` returns all rules (`$all OR enabled = true`) with no limit.
- **Scope grants:** `scope.rs:137` lists all grants for a scope with no limit.
- **Goal loop history:** `core.rs:5055` returns every loop for a thread; `:5168` every turn for a loop.
- **War room:** `war_room_repository.rs:246` returns all contributions for a room.
- **Evolution detail lists:** `evolution_repository.rs:382,491,652` return all candidates/examples/decisions for an experiment.
- **Backup counts:** `backup/mod.rs:176` runs `SELECT count() ... GROUP ALL` per table during backup. Expected for backup, but it is a full scan per table (unmeasured).
- **Proactive dashboard:** `proactive_repository.rs:3291-3308` runs five grouped counts in one statement; each is a scan by owner (unmeasured).
- **Retry loops around transactions:** `proactive_repository.rs:1867,2368,2460` retry select+create up to 4 times on conflict. This is correct optimistic retry, but each attempt is 2-3 round trips (unmeasured).
- **Long transaction with `FOR` loop:** `swarm_repository.rs:927` updates every assignment inside one transaction; `memory.rs:2989` reconciles every change and evidence row inside one transaction. Bounded by input size, but lock duration grows with it (unmeasured).
- **Good patterns worth keeping:** the engine retries begin/commit conflicts (`connection/mod.rs:1303-1400`, `MAX_CONFLICT_ATTEMPTS = 4`); LIVE open is bounded (`live_hub.rs:19`); connection open retries are bounded (`connection/mod.rs:1563-1566`); the API never opens its own datastore client (all access goes through repositories); `live_hub` shares one upstream subscription per table.

## Existing index inventory (from `config/migrations`)

500 index definitions across 263 tables. Format: `table -> indexed field list` (UNIQUE/FULLTEXT/HNSW/DISKANN marked). An additional 82 index definitions live in Rust (schema bootstrap), for 582 unique definitions over 307 tables in total.

| Table | Indexed fields |
|-------|----------------|
| `agent_message` | `owner_id, to_bot, status, created_at`; `owner_id, group_id, created_at`; `owner_id, swarm_id, status, created_at`; `owner_id, created_at` |
| `ambiguous_outcome` | `record_id UNIQUE` |
| `approval` | `state, created_at` |
| `artifact_lineage` | `owner_id, path, sequence`; `owner_id, run_id, created_at` |
| `artifact_lineage_guard` | `owner_id, path UNIQUE` |
| `assessment` | `record_id UNIQUE` |
| `assessment_iteration` | `record_id UNIQUE`; `owner_id, goal_id, step` |
| `assistant_compat` | `record_id UNIQUE`; `owner_id, id UNIQUE`; `owner_id, state, created_at` |
| `assistant_run` | `record_id UNIQUE`; `owner_id, compat_id UNIQUE`; `owner_id, run_id UNIQUE`; `owner_id, thread_id, created_at` |
| `assistant_thread` | `record_id UNIQUE`; `owner_id, compat_id UNIQUE`; `owner_id, thread_id UNIQUE`; `owner_id, created_at` |
| `audit_event` | `created_at`; `seq UNIQUE`; `source_id, source_sequence UNIQUE`; `owner_id, created_at`; `owner_id, seq`; `owner_id, source_id, source_sequence UNIQUE`; `owner_id, kind, seq`; `owner_id, created_at, seq` |
| `audit_source_cursor` | `key UNIQUE` |
| `auth_session` | `token_hash UNIQUE`; `user_id`; `expires_at` |
| `auth_user` | `email_normalized UNIQUE`; `status` |
| `automation` | `enabled, next_run_at`; `owner_id`; `thread_id` |
| `automation_receipt` | `job_id, occurrence_at UNIQUE` |
| `automation_run` | `job_id, started_at`; `started_at` |
| `autopilot_goal` | `owner_id, goal_id UNIQUE`; `owner_id, stage, enrolled_at` |
| `background_run` | `record_id UNIQUE` |
| `benchmark_result` | `record_id UNIQUE`; `suite, created_at` |
| `bot` | `owner_id, name UNIQUE` |
| `bot_model_config` | `owner_id, bot_name UNIQUE` |
| `bot_profile_proposal` | `owner_id, bot_id, created_at`; `owner_id, state` |
| `bot_profile_revision` | `owner_id, bot_id, revision UNIQUE`; `owner_id, bot_id, created_at` |
| `bot_routine` | `owner_id, bot_name, name UNIQUE` |
| `bot_settings` | `owner_id, bot_name, section UNIQUE` |
| `brain_file` | `owner_id, name` |
| `brain_proposal` | `owner_id, status` |
| `capability_composition` | `id UNIQUE`; `name UNIQUE` |
| `capability_doc` | `owner_id, collection, record_id UNIQUE`; `owner_id, collection, state`; `owner_id, collection, thread_id, updated_at`; `collection, state, updated_at, owner_id, record_id` |
| `capability_doc_event` | `event_id UNIQUE`; `owner_id, collection, record_id, seq UNIQUE` |
| `capability_profile` | `bot_name UNIQUE` |
| `capability_record` | `id UNIQUE`; `bot_name, capability UNIQUE` |
| `changefeed_cursor` | `consumer_id, table_name UNIQUE` |
| `company_doc_memory` | `in`; `out` |
| `context_window` | `thread_id, seq UNIQUE`; `thread_id, seq` |
| `context_window_message` | `window_id, position UNIQUE`; `thread_id, window_seq, position`; `search_text FULLTEXT` |
| `corroborated_by` | `out, by_agent`; `in` |
| `credential_request` | `record_id UNIQUE`; `state, created_at` |
| `cron_job` | `owner_id, record_id UNIQUE`; `owner_id, enabled, next_run_at` |
| `cron_job_run` | `owner_id, job_id, started_at`; `owner_id, record_id UNIQUE` |
| `decision_grounded_in` | `in`; `out` |
| `delegation_route` | `owner_id, run_id` |
| `evolution_candidate` | `record_id UNIQUE`; `experiment_id, iteration, created_at`; `owner_id, experiment_id, iteration, created_at` |
| `evolution_decision` | `record_id UNIQUE`; `experiment_id, created_at`; `owner_id, experiment_id, created_at` |
| `evolution_evaluation` | `record_id UNIQUE`; `experiment_id, created_at`; `owner_id, experiment_id, created_at` |
| `evolution_example` | `record_id UNIQUE`; `experiment_id, split`; `owner_id, experiment_id, split` |
| `evolution_experiment` | `record_id UNIQUE`; `target_kind, target_name, created_at`; `owner_id, created_at`; `owner_id, status, created_at` |
| `evolution_trace` | `experiment_id, created_at`; `owner_id, experiment_id, created_at` |
| `evolution_version` | `record_id UNIQUE`; `owner_id, target_kind, target_name, version UNIQUE`; `owner_id, target_kind, target_name, version` |
| `execution_delivery` | `owner_id, run_id, kind UNIQUE` |
| `execution_job` | `owner_id, state, created_at` |
| `expert_catalog` | `ordinal, record_id` |
| `file_write_intent` | `owner_id, path, state, created_at`; `record_id UNIQUE` |
| `file_write_intent_resolution` | `record_id UNIQUE`; `owner_id, created_at` |
| `goal_assessment` | `owner_id, goal_id, created_at`; `owner_id, record_id UNIQUE` |
| `goal_assessment_iteration` | `owner_id, assessment_id, sequence UNIQUE`; `owner_id, record_id UNIQUE` |
| `goal_contract` | `owner_id, goal_id, created_at` |
| `goal_loop` | `owner_id, thread_id, created_at` |
| `goal_loop_turn` | `goal_loop_id, turn` |
| `graph_chunk` | `owner_id, workspace, chunk_id UNIQUE`; `document_id, ordinal`; `text FULLTEXT` |
| `graph_chunk_vec` | `embedding HNSW` |
| `graph_claim` | `owner_id, workspace, claim_id UNIQUE` |
| `graph_community` | `owner_id, workspace, community_id UNIQUE`; `owner_id, workspace, level`; `search_text FULLTEXT`; `embedding DISKANN` |
| `graph_document` | `owner_id, workspace, document_id UNIQUE` |
| `graph_entity` | `owner_id, workspace, entity_id UNIQUE`; `owner_id, workspace, normalized_name UNIQUE`; `search_text FULLTEXT` |
| `graph_entity_uncertain` | `in` |
| `graph_entity_vec` | `embedding HNSW` |
| `graph_mentions` | `out` |
| `graph_rel` | `owner_id, workspace, relation_id UNIQUE`; `out`; `in`; `fact FULLTEXT` |
| `graph_rel_vec` | `embedding HNSW` |
| `handoff_grounded_in` | `in`; `out` |
| `lane_state` | `owner_id, lane_id UNIQUE` |
| `learning_belief` | `key UNIQUE`; `confidence, key` |
| `learning_decision` | `digest UNIQUE`; `recorded_at` |
| `learning_entry` | `owner_id, entry_id UNIQUE`; `title FULLTEXT`; `body FULLTEXT` |
| `learning_feedback` | `id UNIQUE`; `kind, created_at` |
| `linked_to` | `out, kind`; `in, kind` |
| `managed_subagent` | `owner_id, name UNIQUE` |
| `mcp_task` | `owner_id, thread_id, created_at`; `owner_id, record_id UNIQUE`; `status, updated_at`; `status, next_poll_at`; `cancel_requested, next_cancel_at`; `status, notification_status, notification_next_at` |
| `memory_affect_state` | `owner_id, agent_id UNIQUE` |
| `memory_agent_model` | `owner_id, scope, subject_agent, observer_agent UNIQUE`; `owner_id, scope, trust` |
| `memory_bandit` | `owner_id, scope, strategy UNIQUE` |
| `memory_belief` | `owner_id, scope, status`; `owner_id, scope, subject` |
| `memory_blackboard` | `swarm_id, topic`; `swarm_id, state`; `swarm_id, updated_at`; `content FULLTEXT`; `owner_id, swarm_id, topic, key, state`; `owner_id, swarm_id, topic, state, updated_at` |
| `memory_calibration` | `owner_id, scope, kind, created_at` |
| `memory_community` | `owner_id, scope, computed_at` |
| `memory_conflict` | `conflict_id UNIQUE`; `scope, status`; `owner_id, scope` |
| `memory_consolidation` | `proposal_id UNIQUE`; `scope, status`; `owner_id, scope`; `created_at` |
| `memory_consolidation_event` | `scope, created_at` |
| `memory_cue_hit` | `prospective_id`; `owner_id, scope, matched_at` |
| `memory_entity` | `owner_id, scope, name_normalized UNIQUE`; `owner_id, scope, entity_type`; `owner_id, scope, last_seen_at`; `name_normalized FULLTEXT`; `embedding HNSW` |
| `memory_episodic` | `owner_id, scope, created_at` |
| `memory_experience` | `owner_id, scope, enabled`; `owner_id, scope, situation` |
| `memory_fact` | `in, kind`; `out, kind`; `t_valid`; `owner_id, scope` |
| `memory_fact_event` | `fact_id`; `owner_id, scope, created_at` |
| `memory_handoff` | `to_agent, state`; `owner_id, scope, created_at` |
| `memory_hierarchy` | `owner_id, scope, level, created_at`; `parent_id`; `content FULLTEXT`; `embedding HNSW` |
| `memory_item` | `search_text FULLTEXT`; `scope, memory_type`; `owner_id`; `scope, key`; `expires_at`; `content FULLTEXT`; `owner_id, pillar, category, state`; `valid_until`; `owner_id, about, predicate, state`; `owner_id, category, state`; `embedding HNSW` |
| `memory_item_archive` | `record_id UNIQUE`; `content FULLTEXT`; `embedding DISKANN` |
| `memory_lifecycle` | `owner_id, kind UNIQUE` |
| `memory_parametric_registry` | `owner_id, scope, model_id UNIQUE` |
| `memory_preference` | `owner_id, scope, subject, key UNIQUE`; `owner_id, scope, sensitivity, consent` |
| `memory_procedural` | `owner_id, scope, skill_id UNIQUE` |
| `memory_profile` | `owner_id, scope, kind, subject UNIQUE`; `summary FULLTEXT`; `embedding HNSW` |
| `memory_prospective` | `owner_id, scope, state`; `owner_id, state, due_at` |
| `memory_recall_feedback` | `trace_id`; `owner_id, scope, created_at` |
| `memory_recall_trace` | `scope`; `created_at` |
| `memory_reflection` | `owner_id, scope, tree_id, depth`; `parent_id`; `statement FULLTEXT` |
| `memory_rel` | `out, kind`; `in, kind` |
| `memory_semantic` | `owner_id, scope, created_at` |
| `memory_sensory_snapshot` | `owner_id, agent_id, captured_at` |
| `memory_skill` | `owner_id, scope, name_normalized UNIQUE`; `owner_id, scope, status`; `name_normalized FULLTEXT`; `embedding HNSW` |
| `memory_summary` | `owner_id, scope, created_at`; `owner_id, thread_id` |
| `memory_unknown` | `owner_id, scope, state` |
| `memory_vector` | `embedding HNSW` |
| `memory_working` | `owner_id, scope, task_id, key UNIQUE` |
| `memory_working_page` | `owner_id, agent_id, task_id, page_no UNIQUE` |
| `message` | `thread_id, created_at`; `run_id`; `search_text FULLTEXT`; `owner_id, created_at` |
| `migration_attestation` | `version, table_name, owner_id UNIQUE` |
| `mod_audit` | `record_id UNIQUE`; `created_at` |
| `mod_hold` | `record_id UNIQUE`; `state, created_at` |
| `mod_rule` | `record_id UNIQUE`; `position, created_at` |
| `operator_pref` | `owner_id, namespace UNIQUE` |
| `ops_notification` | `owner_id, record_id UNIQUE`; `owner_id, state, created_at`; `owner_id, created_at` |
| `ops_notification_preference` | `owner_id, kind UNIQUE` |
| `persistence_checkpoint` | `owner_id, run_id UNIQUE` |
| `persistence_idempotency` | `owner_id, idempotency_key UNIQUE` |
| `persistence_journal` | `owner_id, run_id, sequence_number UNIQUE` |
| `personal_access_token` | `token_hash UNIQUE`; `user_id`; `revoked_at` |
| `phoenix_board_message` | `record_id UNIQUE`; `thread_id`; `task_id`; `created_at` |
| `phoenix_company_document` | `owner_id, company_id UNIQUE`; `search_text FULLTEXT`; `embedding DISKANN` |
| `phoenix_company_figure` | `owner_id, company_id, figure_id UNIQUE`; `owner_id, company_id, recorded_at`; `owner_id, company_id, basis, recorded_at` |
| `phoenix_company_tick` | `owner_id, company_id, tick_id UNIQUE`; `owner_id, company_id, started_at` |
| `phoenix_estop` | `record_id UNIQUE`; `active_scope UNIQUE`; `created_at` |
| `phoenix_group` | `record_id UNIQUE`; `name UNIQUE` |
| `phoenix_group_document` | `domain, record_id UNIQUE`; `domain, group_id, created_at`; `domain, group_id, key1`; `domain, group_id, order_num` |
| `phoenix_group_parent` | `group_id, parent_id, kind UNIQUE`; `authority_scope UNIQUE`; `group_id, kind, created_at` |
| `phoenix_group_relay` | `record_id UNIQUE`; `message_id, hops UNIQUE` |
| `phoenix_peer_identity` | `owner_id, record_id UNIQUE` |
| `phoenix_peer_invite` | `owner_id, code UNIQUE` |
| `phoenix_peer_pairing` | `owner_id, record_id UNIQUE`; `owner_id, inbound_token_hash` |
| `phoenix_peer_receipt` | `owner_id, message_id, to_peer_id UNIQUE` |
| `phoenix_project` | `owner_id, name UNIQUE`; `owner_id, created_at`; `owner_id, state` |
| `phoenix_project_approval` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_checkpoint` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_claim` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_conflict` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_crew` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_decision` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_event` | `owner_id, project_id, record_id UNIQUE`; `owner_id, project_id, sequence UNIQUE` |
| `phoenix_project_evidence` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_goal` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_handoff` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_lock` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_lock_request` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_presence` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_project_trajectory` | `owner_id, project_id, record_id UNIQUE` |
| `phoenix_workflow` | `record_id UNIQUE`; `name UNIQUE` |
| `phoenix_workflow_event` | `record_id UNIQUE`; `run_id, seq UNIQUE` |
| `phoenix_workflow_plan` | `record_id UNIQUE`; `workflow_id, version UNIQUE` |
| `phoenix_workflow_quarantine` | `record_id UNIQUE`; `created_at` |
| `phoenix_workflow_run` | `record_id UNIQUE`; `workflow_id, created_at` |
| `phoenix_workflow_trigger` | `record_id UNIQUE`; `enabled, due_at` |
| `phoenix_workflow_worktree` | `record_id UNIQUE`; `run_id, created_at` |
| `plan_revision` | `record_id UNIQUE`; `owner_id, goal_id, revision_no` |
| `plugin_state` | `owner_id, plugin_id UNIQUE` |
| `proactive_candidate` | `owner_id, status, priority, created_at`; `owner_id, dedup_key UNIQUE` |
| `proactive_candidate_event` | `owner_id, candidate_id, created_at` |
| `proactive_goal_event` | `owner_id, goal_id, seq UNIQUE` |
| `proactive_notification_outbox` | `state, available_at`; `owner_id, candidate_id UNIQUE` |
| `proactive_notification_preference` | `owner_id UNIQUE` |
| `proactive_outcome` | `owner_id, candidate_id, created_at` |
| `proactive_owner_cursor` | `source, owner_id UNIQUE`; `owner_id, source UNIQUE` |
| `proactive_plan_approval` | `owner_id, candidate_id UNIQUE` |
| `proactive_signal_event` | `owner_id, signal_id, created_at` |
| `proactive_signal_inbox` | `status, available_at`; `owner_id, source, source_event_id UNIQUE` |
| `proactive_signal_receipt` | `owner_id, source, source_event_id UNIQUE` |
| `proactive_source_cursor` | `source UNIQUE` |
| `project` | `owner_id, name UNIQUE`; `owner_id, state` |
| `project_checkpoint` | `project_id, created_at` |
| `project_conflict` | `project_id, created_at` |
| `project_crew` | `project_id, agent UNIQUE` |
| `project_decision` | `project_id, created_at`; `search_text FULLTEXT`; `embedding DISKANN` |
| `project_event` | `project_id, seq UNIQUE` |
| `project_handoff` | `project_id, created_at` |
| `project_lock` | `project_id, resource, state` |
| `project_lock_request` | `project_id, created_at` |
| `project_presence` | `project_id, agent UNIQUE` |
| `project_trajectory` | `project_id, goal_id, step` |
| `prompt_history` | `text FULLTEXT`; `owner_id, created_at` |
| `prompt_template` | `owner_id, kind, name UNIQUE` |
| `provider_diagnostic` | `record_id UNIQUE`; `owner_id, provider, created_at` |
| `provider_route` | `record_id UNIQUE` |
| `queued_message` | `thread_id, created_at, record_id` |
| `read_cursor` | `owner_id, channel, scope_id UNIQUE` |
| `recalled` | `out, at`; `in` |
| `recipe_doc` | `owner_id, slug UNIQUE`; `title FULLTEXT`; `description FULLTEXT`; `prompt FULLTEXT` |
| `recipe_runs` | `owner_id`; `owner_id, state` |
| `repair_attempt` | `record_id UNIQUE`; `loop_id, iteration` |
| `repair_handoff` | `record_id UNIQUE`; `state, created_at` |
| `review_scorecard` | `owner_id, thread_id, created_at`; `owner_id, created_at` |
| `roaming_node` | `owner_id, kind, node_id UNIQUE` |
| `routing_decision` | `owner_id, created_at` |
| `rsi_prediction` | `record_id UNIQUE`; `created_at` |
| `run_event` | `run_id, seq`; `run_id, seq UNIQUE`; `owner_id, created_at` |
| `run_progress` | `record_id UNIQUE` |
| `run_recovery` | `record_id UNIQUE` |
| `runtime_config` | `owner_id, section UNIQUE` |
| `runtime_config_audit` | `owner_id, at` |
| `scheduled_job` | `state, next_run_at`; `owner_id` |
| `scheduled_run` | `job_id, scheduled_instant UNIQUE`; `job_id, started_at` |
| `scope_grant` | `record_id UNIQUE`; `owner_id, scope_id` |
| `semantic_memory_conflict` | `owner_id, evidence_id UNIQUE`; `owner_id, scope, created_at` |
| `session_message` | `to_session_id, created_at`; `to_session_id, status`; `owner_id, to_session_id, status` |
| `session_peer` | `name UNIQUE`; `session_id`; `owner_id, name UNIQUE` |
| `session_snapshot` | `record_id UNIQUE`; `owner_id, session_id, current` |
| `side_effect` | `owner_id, run_id, created_at`; `owner_id, status, created_at` |
| `skill` | `name UNIQUE` |
| `skill_curator` | `record_id UNIQUE`; `created_at` |
| `skill_doc` | `owner_id, slug UNIQUE`; `name FULLTEXT`; `description FULLTEXT`; `body_md FULLTEXT`; `embedding DISKANN` |
| `skill_graph` | `from_skill, to_skill, relation UNIQUE` |
| `skill_pin` | `skill_name UNIQUE` |
| `skill_proposal` | `record_id UNIQUE`; `skill_name, state, created_at` |
| `skill_revision` | `record_id UNIQUE`; `skill_name, version UNIQUE` |
| `skill_tier` | `skill_name UNIQUE`; `tier, skill_name` |
| `skill_usage` | `skill_name UNIQUE`; `count` |
| `snapshot_import` | `record_id UNIQUE` |
| `soul_doc` | `owner_id, kind, scope_id UNIQUE` |
| `subagent_batch` | `owner_id, state, created_at` |
| `subagent_batch_task` | `owner_id, batch_id, position UNIQUE`; `owner_id, batch_id, state` |
| `swarm` | `owner_id` |
| `swarm_member` | `in, out UNIQUE` |
| `swarm_plan_revision` | `swarm_id, version UNIQUE`; `owner_id, swarm_id, state` |
| `task` | `state, created_at`; `owner_id, state, updated_at`; `goal_id`; `owner_id, board_id` |
| `task_dep` | `out`; `in` |
| `task_event` | `task_id, seq UNIQUE`; `kind, to_state, created_at, record_id`; `kind, created_at, record_id`; `owner_id, created_at` |
| `task_route` | `source_task_id, target_task_id UNIQUE`; `owner_id, goal_id` |
| `task_run` | `in, out UNIQUE`; `owner_id, in, attempt` |
| `task_swarm` | `in, out UNIQUE`; `out` |
| `thread` | `session_name UNIQUE` |
| `thread_agent_message` | `owner_id, thread_id, created_at` |
| `thread_agent_roster` | `owner_id, thread_id, agent_name UNIQUE` |
| `thread_artifact` | `owner_id, thread_id, created_at` |
| `thread_branch` | `owner_id, thread_id, created_at` |
| `thread_feedback` | `owner_id, thread_id, created_at` |
| `thread_history` | `owner_id, thread_id, seq UNIQUE` |
| `thread_scheduled_task` | `owner_id, thread_id, created_at` |
| `thread_state` | `owner_id, thread_id, key UNIQUE` |
| `thread_suggestion` | `owner_id, thread_id, created_at` |
| `thread_upload` | `owner_id, thread_id, created_at` |
| `tool_effect_reconciliation` | `owner_id, run_id, call_id, created_at` |
| `tool_invocation` | `run_id, call_id UNIQUE`; `owner_id, run_id, tool_name, args_digest, started_at`; `owner_id, status` |
| `uncertain_about` | `out`; `in` |
| `unification_audit` | `kind, at`; `owner_id, at` |
| `usage_record` | `owner_id, record_id UNIQUE`; `owner_id, run_id`; `owner_id, created_at` |
| `war_room` | `owner_id, record_id UNIQUE`; `owner_id, state, created_at` |
| `war_room_contribution` | `owner_id, record_id UNIQUE`; `owner_id, room_id, round, created_at` |
| `workflow_gate` | `owner_id, gate_id UNIQUE` |
| `workforce_event` | `owner_id, entity_kind, entity_id, seq UNIQUE`; `owner_id, entity_kind, entity_id, created_at`; `owner_id, created_at` |
| `worktree` | `record_id UNIQUE` |
| `worktree_change` | `record_id UNIQUE` |
| `worktree_integration` | `record_id UNIQUE` |

Notably absent from the inventory: `run`, `memory_fact`'s owner index is graph-shaped, `thread` has no owner index, `worktree`/`worktree_change` have only record ids.

## Recommended fix order

1. **Add the missing `run` and `thread` indexes** (findings 1, 4) - one migration, no behavior change, largest scan reduction.
2. **Shorten the claim transaction** (findings 2, 9): batch per-bot/per-goal/per-swarm counts and limits before the candidate loop; keep only the claim write inside.
3. **Batch thread fork** (finding 3) into one transaction with a bulk `INSERT`.
4. **Push pagination into SQL** for scheduled jobs, skills, worktrees (findings 6, 7, 8) and stop the in-memory `.take(limited)` pattern.
5. **Batch the recovery loops** (finding 5) with `IN $runs` aggregates and set-based updates.
6. **Add a per-query timeout** in the engine (finding 21), configurable per caller class.
7. **Consolidate realtime** on `SharedTableLiveHub` and, where supported, a server-side owner filter (findings 22, 23).
8. **Targeted index additions** for approval, scheduled_run, peer pairing, delegation, worktree (findings 11-14, 8).
9. **Projection pass** over the hottest `SELECT *` reads (finding 10).
10. **Optimistic locking** for blind content updates (finding 20).
