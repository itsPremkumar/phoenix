# Live SurrealDB index audit

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06. Scope: the live Phoenix SurrealDB store and the query shapes
issued by `crates/platform/storage/**`. Read-only audit: no `cargo`, no schema
writes, no `DEFINE INDEX` executed, nothing written to the database. Only
`INFO`, `SELECT`, and `EXPLAIN` statements were run.

Method: `INFO FOR DB`; `INFO FOR TABLE` for the largest tables;
`SELECT count() FROM <t> GROUP ALL` for record counts; `rg` over
`crates/platform/storage/**/src` for `SELECT ... FROM <table> ... WHERE`
shapes; then `EXPLAIN` for each representative shape against the live store,
using real record ids but with every literal redacted as a bind parameter
(`$owner`, `$run`, `$thread`, ...) in this document. The password was read
from the store's password file by the shell and never printed; it is not in
this document.

Store: `ws://127.0.0.1:8000` (HTTP for the CLI), namespace `phoenix`,
database `phoenix` (from `phoenix.toml [database.surreal]`). Server binary
4.0.1 for windows on x86_64; `INFO FOR DB` reports `compatibility: 4`.
The store was not running when the audit began; it was started with the
install's own service command (`surreal start --bind 127.0.0.1:8000 --user root
surrealkv://<appdata>/surreal-data`) before querying. Counts are point-in-time.

## Table sizes

| Table | Records |
|---|---:|
| run_event | 436 |
| audit_event | 175 |
| agent_message | 165 |
| message | 161 |
| memory_item | 148 |
| memory_vector | 145 |
| usage_record | 88 |
| thread | 45 |
| run | 37 |
| tool_invocation | 36 |
| task | 35 |
| memory_semantic | 30 |
| schema_version | 28 |
| prompt_history | 20 |
| skill_doc | 16 |
| phoenix_project | 12 |
| bot | 11 |
| skill | 10 |
| task_event | 7 |
| memory_episodic | 6 |
| memory_working | 6 |
| war_room | 4 |
| phoenix_company_document | 2 |
| phoenix_meta | 2 |
| thread_history | 1 |
| project | 0 |

Also empty at audit time: `session`, `session_message`, `message_search`,
`message_search_vector`, `run_progress`, `phoenix_project_event`,
`phoenix_subagent_event`, `learned_from`, `memory_block`, `graph_chunk`,
`graph_entity`, `graph_claim`, `graph_rel`, `memfs_file`, `context_window`,
`context_window_message`, `queued_message`, `assistant_run`, `assistant_thread`,
`task_run`, `task_dep`, `session_snapshot`, `phoenix_workflow_event`,
`phoenix_swarms_run_event`. Note `project` is empty while `phoenix_project`
holds the live project rows (12); the old `project` table is not the hot one.

## Query audit

Plan column is the `EXPLAIN` output (redacted). "Scan" means a full
`TableScan` of the table. Severity: **High** = full scan on a hot path of an
unbounded table, **Medium** = full scan on a warm path or a missing index
that forces post-filter/sort on a growing table, **Low** = small or bounded
table, or a sort that only touches a few rows.

| # | Table | Query shape (redacted) | Source | Index chosen | Scan | Recommended index | Severity |
|---:|---|---|---|---|---|---|---|
| 1 | run_event | `SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1` | `core.rs:635` | `run_event_run` (backward) | no | — (covered) | OK |
| 2 | run_event | `SELECT * FROM run_event WHERE run_id = $run AND seq > $after ORDER BY seq ASC LIMIT $n` | `core.rs:2922` | `run_event_run` (range) | no | — (covered) | OK |
| 3 | run_event | `SELECT * FROM run_event WHERE run_id = $run AND owner_id = $owner AND kind = $kind ORDER BY seq DESC LIMIT 1` | `core.rs:2988` | `run_event_run` + Filter(owner, kind) | no | — (run_id is selective) | Low |
| 4 | task | `SELECT * FROM task WHERE owner_id = $owner AND state = 'running' AND (lease_expires = NONE OR lease_expires <= time::now())` | `core.rs:1176` | `task_proactive_stall_scan_v2` + Filter(lease) | no | — (covered) | OK |
| 5 | task | `SELECT * FROM task WHERE owner_id = $owner AND goal_id.state = 'active' AND state IN [...] ORDER BY priority DESC, created_at ASC LIMIT 64` | `core.rs:963` | BitmapAnd `task_board` + `task_state`, then Filter + Sort | no | optional `task` (owner_id, state, priority, created_at) | Low |
| 6 | task | `SELECT * FROM task WHERE owner_id = $owner AND state = $state ORDER BY updated_at DESC LIMIT $n` | `core.rs:3099` | `task_proactive_stall_scan_v2` | no | — (covered) | OK |
| 7 | task | `SELECT * FROM task WHERE record_id = $id AND owner_id = $owner AND state = 'running' AND lease_owner = $worker AND attempt = $attempt LIMIT 1` | `core.rs:1581` | `task_proactive_stall_scan_v2` + Filter(record_id, lease, attempt) | no | `task_owner_record` (owner_id, record_id) UNIQUE | Medium |
| 8 | task | `SELECT count() FROM task WHERE owner_id = $owner AND assigned_bot = $bot AND state = 'running' AND lease_expires > time::now() GROUP ALL` | `core.rs:1008` | `task_proactive_stall_scan_v2` + Filter(assigned_bot, lease) | no | `task_assignee` (owner_id, assigned_bot, state) | Low |
| 9 | task_event | `SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1` | `core.rs:723` | `task_event_task_seq` (backward) | no | — (covered) | OK |
| 10 | task_event | `SELECT * FROM task_event WHERE task_id = $task AND owner_id = $owner ORDER BY seq ASC LIMIT $n` | `core.rs:910` | `task_event_task_seq` + Filter(owner) | no | — (covered) | OK |
| 11 | message | `SELECT * FROM message WHERE thread_id = $thread AND owner_id = $owner ORDER BY created_at DESC, record_id DESC LIMIT $n` | `core.rs:1816` | BitmapAnd `message_owner_created` + `message_thread`, then Sort | no | `message_thread_owner_created` (thread_id, owner_id, created_at) | Medium |
| 12 | message | `SELECT * FROM message WHERE run_id = $run AND owner_id = $owner ORDER BY created_at ASC` | `core.rs:1834` | `message_owner_created` + Filter(run_id) | no | `message_run_created` (run_id, created_at) | Medium |
| 13 | message | `SELECT count() FROM message WHERE owner_id = $owner AND thread_id = $thread AND run_id = $run AND role = 'user' GROUP ALL` | `core.rs:2106` | BitmapAnd `message_run` + `message_owner_created` + `message_thread` | no | — (covered) | OK |
| 14 | thread | `SELECT * FROM thread WHERE record_id = $id AND owner_id = $owner LIMIT 1` | `core.rs:1644` | none | **yes** | `thread_owner_record` (owner_id, record_id) UNIQUE | **High** |
| 15 | thread | `SELECT * FROM thread WHERE owner_id = $owner ORDER BY created_at DESC, id DESC LIMIT $n START $offset` | `core.rs:1672` | none | **yes** | `thread_owner_created` (owner_id, created_at) | **High** |
| 16 | run | `SELECT * FROM run WHERE record_id = $id AND owner_id = $owner LIMIT 1` | `core.rs:2018` | none | **yes** | `run_owner_record` (owner_id, record_id) UNIQUE | **High** |
| 17 | run | `SELECT * FROM run WHERE owner_id = $owner AND state NOT IN [...] ORDER BY created_at ASC` | `core.rs:2072` | none | **yes** | `run_owner_created` (owner_id, created_at) | Medium |
| 18 | usage_record | `SELECT * FROM usage_record WHERE owner_id = $owner AND run_id = $run ORDER BY created_at DESC, record_id DESC LIMIT $n` | `core.rs:2505` | `usage_record_owner_run` + Sort | no | `usage_record_owner_run_created` (owner_id, run_id, created_at) | Low |
| 19 | usage_record | `SELECT count(), math::sum(cost_micros) FROM usage_record WHERE owner_id = $owner GROUP ALL` | `core.rs:2544` | `usage_record_owner_created` | no | — (covered) | OK |
| 20 | audit_event | `SELECT * FROM audit_event WHERE owner_id = $owner AND seq > $after AND kind = $kind ORDER BY seq ASC LIMIT $n` | `audit_repository.rs:351` | `audit_event_owner_kind_seq` (range) | no | — (covered) | OK |
| 21 | memory_item | `SELECT record_id FROM memory_item WHERE owner_id = $owner AND category = 'context' AND about = $thread AND state = 'active' AND (valid_until IS NONE OR valid_until > time::now()) ORDER BY created_at DESC LIMIT 1` | `memory_substrate.rs:1593` | BitmapAnd `memory_item_intentions` + `memory_item_fact` + `memory_item_valid_until`, then Sort | no | — (covered) | OK |
| 22 | memory_item | `SELECT record_id FROM memory_item WHERE owner_id = $owner AND workspace = $workspace AND pillar = $pillar AND category = $category AND state = $state ORDER BY created_at ASC LIMIT $n` | `memory_substrate.rs:2814` | `memory_item_substrate` + Filter(workspace) + Sort | no | `memory_item_workspace` (owner_id, workspace, state, created_at) | Low |
| 23 | schema_version | `SELECT version, name, checksum FROM schema_version ORDER BY version` | `connection/mod.rs:437` | none | **yes** | `schema_version_version` (version) UNIQUE | Low |
| 24 | bot | `SELECT * FROM bot WHERE owner_id = $owner AND name = $name LIMIT 1` | `bot_repository.rs:447` | `bot_owner_name` | no | — (covered) | OK |

Totals: 24 shapes audited, 5 full table scans, 6 shapes limited by a missing
or non-matching index (post-filter or sort), 13 fully covered.

## Existing index inventory of the audited tables

From `INFO FOR TABLE`:

- `run_event`: `run_event_owner_created` (owner_id, created_at),
  `run_event_run` (run_id, seq), `run_event_run_seq_unique` (run_id, seq UNIQUE).
- `task`: `task_board` (owner_id, board_id), `task_goal` (goal_id),
  `task_proactive_stall_scan_v2` (owner_id, state, updated_at),
  `task_state` (state, created_at).
- `task_event`: `task_event_owner_created`, `task_event_proactive_failure_scan`,
  `task_event_proactive_ready_scan`, `task_event_task_seq` (task_id, seq UNIQUE).
- `message`: `message_owner_created` (owner_id, created_at), `message_run`
  (run_id), `message_search` (FULLTEXT), `message_thread` (thread_id, created_at).
- `memory_item`: 11 indexes including `memory_item_substrate` (owner_id,
  pillar, category, state), `memory_item_intentions` (owner_id, category,
  state), `memory_item_fact` (owner_id, about, predicate, state),
  `memory_item_valid_until`, HNSW and FULLTEXT.
- `memory_vector`: `memory_vector_hnsw` only.
- `usage_record`: `usage_record_owner_created`, `usage_record_owner_created_v2`
  (identical), `usage_record_owner_record` (owner_id, record_id UNIQUE),
  `usage_record_owner_run` (owner_id, run_id).
- `audit_event`: 7 indexes including `audit_event_owner_kind_seq`,
  `audit_event_owner_seq`, `audit_event_seq` (seq UNIQUE).
- `tool_invocation`: `tool_invocation_call` (run_id, call_id UNIQUE),
  `tool_invocation_lookup`, `tool_invocation_pending`.
- `thread`: `thread_session_name` (session_name UNIQUE) only.
- `run`: **no indexes**.
- `schema_version`: **no indexes**.
- `bot`: `bot_owner_name` (owner_id, name UNIQUE).
- `phoenix_project`: `phoenix_project_owner_created`, `phoenix_project_owner_name`.
- `memory_semantic`, `memory_episodic`: one scope index each; `memory_working`:
  one unique key index; `war_room`: two; `skill`, `skill_doc`, `prompt_history`:
  their own FTS/unique/vector indexes; `phoenix_meta`: none.

## Findings

### Full scans (5)

1. **`thread` by `record_id` + `owner_id`** (`core.rs:1644`) and
   **`thread` list by owner** (`core.rs:1672`). The only thread index is the
   unique `session_name`, so both hot chat-path lookups scan the table and the
   list also sorts in memory. `thread` grows with every conversation.
2. **`run` by `record_id` + `owner_id`** (`core.rs:2018`). `run` has no
   indexes at all; this is the `get_run` path hit on every run resume/inspect.
3. **`run` active list** (`core.rs:2072`). Same missing index family; also
   `SELECT owner_id FROM run WHERE state NOT IN [...]` (`core.rs:2031`) scans
   without an owner filter.
4. **`schema_version` ordered by version** (`connection/mod.rs:437`). Bounded
   at 28 rows today (one per migration), so cheap; a unique version index makes
   the startup check an index walk and enforces the one-row-per-version
   invariant.

### Missing-index post-filters / sorts (6)

- `message` grows fastest and both thread paging (#11) and run history (#12)
  sort after a bitmap/owner index scan. A `(thread_id, owner_id, created_at)`
  index removes the sort for the main chat page; `(run_id, created_at)` serves
  the run transcript path, where the existing `message_run` (run_id only) was
  not even chosen.
- `task` record lookups (#7) filter `record_id`, `lease_owner`, `attempt`
  after an `(owner_id, state)` index scan; `record_id` has no index at all.
  `task` is small today but every task mutation uses this shape.
- `task` per-bot running counts (#8) filter `assigned_bot`; no index contains it.
- `usage_record` owner+run listing (#18) sorts because `usage_record_owner_run`
  has no `created_at`.
- `memory_item` filtered list (#22) filters `workspace` after
  `memory_item_substrate` and sorts; workspace is not in any index.

### Duplicate / overlapping indexes

- `run_event_run` (run_id, seq) is fully covered by
  `run_event_run_seq_unique` (run_id, seq UNIQUE) for lookups; the non-unique
  copy is redundant.
- `usage_record_owner_created` and `usage_record_owner_created_v2` are
  identical definitions.

Removing indexes is DDL and is out of scope here; listed as cleanup candidates
for the lane that owns migrations.

## Cleanup pass 0107: index hygiene (2026-12-08)

Method: the full boot migration set (every file the engine applies, staged
0026-0029 excluded) was replayed into an isolated SurrealDB 4.0.1 test store,
each candidate table was seeded with 60-180 rows, every query shape below was
run as `EXPLAIN` with all indexes, then the ten candidate indexes were removed
and the same probes re-run. A candidate was dropped only when every plan stayed
index-backed and the longer index took over. Raw plans:
`.superpowers/sdd/surrealdb-indexes/explain/task7-explain.log` and
`task7-supplement.log`.

| Dropped index | Table | Probes | Plan before | Plan after |
|---|---|---|---|---|
| `run_event_run` (run_id, seq) | run_event | last seq, seq range, owner+kind, run IN | `run_event_run` | `run_event_run_seq_unique` |
| `context_window_thread_seq` (thread_id, seq) | context_window | last, seq point, full list | `context_window_thread_seq` | `context_window_thread_seq_unique` |
| `evolution_version_history` (owner, kind, name, version) | evolution_version | list, next version, version point | `evolution_version_history` | `evolution_version_unique` |
| `audit_event_owner_created` (owner, created_at) | audit_event | owner+created range | `audit_event_owner_created` | `audit_event_owner_recent` |
| `message_run` (run_id) | message | run transcript, run count bitmap | `message_run` | `message_run_created` |
| `usage_record_owner_run` (owner, run) | usage_record | run page, run sum | `usage_record_owner_run` | `usage_record_owner_run_created` |
| `usage_record_owner_created_v2` (owner, created_at) | usage_record | owner aggregate | never chosen (`usage_record_owner_created` served it) | unchanged |
| `memory_item_owner` (owner_id) | memory_item | owner count, owner select, owner+scope | `memory_item_owner` | `memory_item_fact` (owner-leading) |
| `recipe_runs_owner` (owner_id) | recipe_runs | owner+state, thread+owner | `recipe_runs_owner` | `recipe_runs_owner_state` |
| `memory_blackboard_topic` (swarm, topic) | memory_blackboard | topic+key, topic+state, state only, owner+swarm | never chosen (`memory_blackboard_section` / `section_state` / `updated` served them) | unchanged |

Deliberately kept:

- `schema_version_version` - not a duplicate: the record key is a string while
  `version` is an int, so `WHERE version >= N ORDER BY version` still needs it.
- `audit_event_owner_recent` (owner, created_at, seq) - the longer index that
  replaced `audit_event_owner_created`.
- `memory_blackboard_state` (swarm, state) and `memory_blackboard_updated`
  (swarm, updated_at) - queries bind no `topic`, so neither
  `memory_blackboard_section` nor `memory_blackboard_section_state` can serve
  them; `memory_blackboard_updated` was in fact chosen for the state-only and
  owner+swarm probes.
- `proactive_owner_cursor_owner_source` - staged 0028 is not applied; the 0024
  `proactive_owner_cursor_source_owner` (source, owner) UNIQUE stays.

## Gap-fill pass 0108: missing indexes (2026-12-08)

Method: every `SELECT ... FROM <table> ... WHERE` shape under
`crates/**/src` was matched against the `DEFINE INDEX` inventory, then each
candidate was `EXPLAIN`ed against the isolated store with 30-120 seeded rows.
An index was added only when the plan was a full `TableScan` (or an unbounded
owner-partition scan whose filter/sort the index removes) and the added index
is the access path afterwards.

Round-2 re-capture (review fix): the first capture replayed a migrations
directory that already contained 0108, so its "before" plans were not a true
0104-only state. The plans below now come from two distinct fresh namespace
replays: `task8-round2-before-0104.log` (boot set through 0104 only) and
`task8-round2-after-final.log` (the final boot set: 0104 + 0107 + 0108).
`task8-medium-supplement.log` holds the follow-up probes for
scheduled_job/estop/group-name. Both logs live in
`.superpowers/sdd/surrealdb-indexes/explain/`.

| Table | Query shape | Before | After (0108 index) | Status |
|---|---|---|---|---|
| goal | `record_id = $id AND owner_id = $o` | TableScan | `goal_owner_record` | added |
| goal | `owner_id = $o ORDER BY created_at` | TableScan + Sort | `goal_owner_created` | added |
| goal | `state = 'active' ORDER BY updated_at` | TableScan + Sort | `goal_state_updated` | added |
| goal | `state = 'completed' ... ORDER BY completed_at, record_id` | TableScan + Sort | `goal_state_completed` (IndexScan; tie-break sort stays) | added |
| run | `state IN (...) AND finished_at cursor ORDER BY finished_at, record_id` | TableScan + Sort | `run_state_finished` | added |
| run | `state NOT IN (...)` | TableScan | - | not indexed: a negated set is not an index access; maintenance sweep |
| task | stall scan `state IN (...) AND updated_at/lease_expires` | UnionIndexScan `task_state` | - | not indexed: already index-backed, only a post-sort remains |
| memory_vector | `owner_id = $o AND scope = $s ... ORDER BY updated_at` | TableScan | `memory_vector_owner_scope_updated` | added |
| memory_vector | `owner_id = $o AND record_id IN [...]` | TableScan | `memory_vector_owner_record` | added |
| memory_vector | `owner_id = $o AND scope = $s` count | TableScan | IndexCountScan | added |
| memory_item | `record_id = $id / IN $ids AND owner_id = $o` | IndexScan `memory_item_owner` + Filter (0104-only) | IndexScan `memory_item_fact` + Filter (final: 0107 removed `memory_item_owner`) | not indexed: `record_id` equals the record key; rewrite to `id = type::record('memory_item', $id)` in the repository task |
| agent_message | `record_id = $id AND owner_id = $o` | IndexScan `agent_message_group` + Filter | `agent_message_owner_record` | added |
| agent_message | `record_id = $id` (no owner) | TableScan | TableScan | not indexed: record key rewrite, same as above |
| proactive_candidate | `record_id = $id AND owner_id = $o` | IndexScan `proactive_candidate_dedup` + Filter | `proactive_candidate_owner_record` | added |
| proactive_candidate | `status = $s AND expires_at > now ORDER BY priority, created_at` | TableScan + Sort | `proactive_candidate_status_priority` | added |
| phoenix_project | `record_id = $id AND owner_id = $o` | IndexScan `phoenix_project_owner_created` + Filter | `phoenix_project_owner_record` | added |
| scheduled_run | `status IN (...) AND finished_at cursor` | TableScan + Sort | `scheduled_run_status_finished` | added |
| scheduled_run | `status = 'running' ORDER BY started_at` | TableScan + Sort | `scheduled_run_status_finished` (status prefix) | added |
| thread | `owner_id = $o ORDER BY updated_at` | IndexScan + Sort | `thread_owner_updated` | added |
| run_progress | `owner_id = $o AND background_run_id = $b ORDER BY created_at` | TableScan | `run_progress_owner_background_created` | added |
| run_recovery | `owner_id = $o AND run_id = $r ORDER BY created_at` | TableScan | `run_recovery_owner_run_created` | added |
| ambiguous_outcome | `owner_id AND run_id AND resolution ORDER BY created_at` | TableScan | `ambiguous_outcome_owner_run_resolution` | added |
| memory_proposal | `owner_id = $o ... ORDER BY created_at, proposal_id` | TableScan + Sort | `memory_proposal_owner_created` | added |
| proactive_signal_inbox | `owner_id = $o AND status = $s ORDER BY updated_at` | BitmapScan + Sort | `proactive_signal_inbox_owner_updated` | added |
| proactive_signal_inbox | `record_id = $id` (no owner) | TableScan | - | not indexed: record key rewrite |
| proactive_notification_outbox | `owner_id = $o ORDER BY created_at` | IndexScan + Sort | `proactive_notification_outbox_owner_created` | added |
| memory_prospective | `state = 'pending' AND due_at <= now ORDER BY due_at` | TableScan + Sort | `memory_prospective_state_due` | added |
| memory_belief | `belief_id = $id AND owner_id = $o` | IndexScan + Filter | `memory_belief_owner_belief` | added |
| memory_working | `owner_id AND scope ORDER BY created_at` | IndexScan + Sort | `memory_working_owner_scope_created` | added |
| memory_recall_trace | `owner_id AND scope ORDER BY created_at` | IndexScan + Sort + Filter | `memory_recall_trace_owner_scope_created` | added |
| memory_conflict | `owner_id AND scope AND status ORDER BY created_at` | BitmapScan + Sort | `memory_conflict_owner_scope_created` | added |
| memory_consolidation | `owner_id AND scope AND status ORDER BY created_at` | IndexScan + Sort | `memory_consolidation_owner_scope_created` | added |
| graph_document | `owner_id AND workspace ORDER BY updated_at` | IndexScan + Sort | `graph_document_owner_workspace_updated` | added |
| graph_claim | `owner_id AND workspace AND (subject_id = $id OR object_id = $id) ORDER BY created_at` | IndexScan + Sort | `graph_claim_owner_workspace_created` (sort removed; OR stays a filter) | added |
| graph_community | `owner_id AND workspace AND level ORDER BY node_count` | `graph_community_level` | - | already covered |
| session_snapshot | `owner_id AND session_id ORDER BY created_at` | IndexScan + Sort | `session_snapshot_owner_session_created` | added |
| session_snapshot | `owner_id AND session_id AND current = true` | `session_snapshot_session` | - | already covered |
| war_room | `owner_id ORDER BY created_at, record_id` | IndexScan `war_room_owner_record` + Sort | - | not added: `(owner, created_at, record_id)` displaces the better `war_room_owner_state` plan for the state query, and the table is small |
| scheduled_job | `owner_id ORDER BY created_at, record_id` | IndexScan `scheduled_job_owner` + Sort | `scheduled_job_owner_created` | added |
| scheduled_job | `ORDER BY created_at, record_id` (admin list) | TableScan + Sort | `scheduled_job_created` | added |
| phoenix_company_document | `owner_id AND company_id` | `phoenix_company_document_owner_company` | - | already covered |
| phoenix_group | `name = $name` (admin) | `phoenix_group_name` UNIQUE | `phoenix_group_name_lookup` | replaced: name is per-owner |
| phoenix_group | `name = $name AND owner_id = $o` | IndexScan `phoenix_group_name` + Filter | `phoenix_group_name_lookup` + Filter (the planner does not pick `phoenix_group_owner_name`) | added (uniqueness), plan unchanged |
| phoenix_group | `owner_id ORDER BY created_at` | TableScan + Sort | `phoenix_group_owner_created` | added |
| phoenix_group | `parent_id = $p ORDER BY created_at` | TableScan + Sort | `phoenix_group_parent_created` | added |
| phoenix_group | `project_id = $p ORDER BY created_at` | TableScan + Sort | `phoenix_group_project_created` | added |
| phoenix_estop | `scope AND state ORDER BY created_at, record_id` | TableScan + Sort | `phoenix_estop_scope_state_created` | added |
| phoenix_estop | `ORDER BY created_at, record_id` | TableScan + Sort | `phoenix_estop_created_record` | added |
| kv | `key = $key` | TableScan | - | not indexed: `kv` get/delete already uses the `kv:<key>` record key; rewrite the query in the repository task |

`phoenix_group_name` was globally `UNIQUE`; the request path resolves names
per owner, so 0108 replaces it with `(owner_id, name) UNIQUE` and keeps a plain
`name` index for the installation-level admin lookup. The planner still prefers
the plain `name` index for the `(name, owner)` query (the owner predicate stays a
filter); the `(owner_id, name) UNIQUE` index enforces the per-owner invariant.

Cross-check: the same round-2 final replay re-ran the 0107 probes. Every row in
the cleanup table above kept its post-0107 plan (`run_event_run_seq_unique`,
`context_window_thread_seq_unique`, `evolution_version_unique`,
`audit_event_owner_recent`, `usage_record_owner_run_created`,
`recipe_runs_owner_state`), and the `memory_item` lookups now use
`memory_item_fact` instead of the removed `memory_item_owner`.

## Proposed append-only migration sketch

Not created. The migration lane owns the real file; the next free number is
after `0103_runtime_config.surql`. Sketch only:

```surql
-- 0104_index_audit_additions.surql (PROPOSAL ONLY - do not create here)
-- Phase 1: hot-path lookups that currently full-scan.
DEFINE INDEX thread_owner_record ON thread FIELDS owner_id, record_id UNIQUE;
DEFINE INDEX thread_owner_created ON thread FIELDS owner_id, created_at;
DEFINE INDEX run_owner_record ON run FIELDS owner_id, record_id UNIQUE;
DEFINE INDEX run_owner_created ON run FIELDS owner_id, created_at;
-- Phase 2: growing tables with post-filter/sort.
DEFINE INDEX message_thread_owner_created ON message FIELDS thread_id, owner_id, created_at;
DEFINE INDEX message_run_created ON message FIELDS run_id, created_at;
DEFINE INDEX task_owner_record ON task FIELDS owner_id, record_id UNIQUE;
-- Phase 3: low-severity / bounded.
DEFINE INDEX usage_record_owner_run_created ON usage_record FIELDS owner_id, run_id, created_at;
DEFINE INDEX task_assignee ON task FIELDS owner_id, assigned_bot, state;
DEFINE INDEX memory_item_workspace ON memory_item FIELDS owner_id, workspace, state, created_at;
DEFINE INDEX schema_version_version ON schema_version FIELDS version UNIQUE;
-- Cleanup candidates (separate review):
-- REMOVE INDEX run_event_run ON run_event;
-- REMOVE INDEX usage_record_owner_created_v2 ON usage_record;
```

All statements are additive `DEFINE INDEX`; none edits an applied migration.
Building the HNSW/FULLTEXT indexes is unaffected. Index builds on a live store
should follow the project's migration procedure (another lane).

## Caveats

- Counts and plans are a single point in time; the store is live and small
  (largest table 436 rows), so scan costs are milliseconds today. Severity is
  weighted by growth (message, run_event, thread, run, memory_item) rather than
  current latency.
- `EXPLAIN` was run with literal probe values from the store; this document
  shows them as bind parameters. Plan choice can change with parameter
  selectivity (e.g. `message_run` exists but was not chosen for #12).
- `INFO FOR TABLE` shows no `ANALYZE` statistics requirement in this version;
  plans reflect the current planner heuristics.
- No `cargo` was run and no database write was issued by this audit.
