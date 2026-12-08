-- Phoenix schema migration: 0108_index_gap_fill.surql
-- Missing-index batch from the fresh audit (docs/consolidation/audits/
-- surrealdb-index-audit.md). Every index below was proven by EXPLAIN against
-- an isolated SurrealDB 4.0.1 test store seeded with representative rows: the
-- query was a TableScan (or an unbounded owner-partition scan) before, and the
-- index is the access path after. Raw plans:
-- .superpowers/sdd/surrealdb-indexes/explain/task8-high-before.log and
-- task8-medium.log.
--
-- Append-only: no applied migration is edited. Every statement is idempotent.
-- @phoenix-statement

    -- High-priority batch: hot paths that full-scanned.
    --
    -- goal had no indexes at all.
    DEFINE INDEX IF NOT EXISTS goal_owner_record ON goal FIELDS owner_id, record_id;
    DEFINE INDEX IF NOT EXISTS goal_owner_created ON goal FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS goal_state_updated ON goal FIELDS state, updated_at;
    DEFINE INDEX IF NOT EXISTS goal_state_completed ON goal FIELDS state, completed_at;
    -- proactive run cursor: state IN (...) AND finished_at cursor.
    DEFINE INDEX IF NOT EXISTS run_state_finished ON run FIELDS state, finished_at;
    -- memory_vector had only the HNSW index.
    DEFINE INDEX IF NOT EXISTS memory_vector_owner_record ON memory_vector FIELDS owner_id, record_id;
    DEFINE INDEX IF NOT EXISTS memory_vector_owner_scope_updated ON memory_vector FIELDS owner_id, scope, updated_at;
    -- record-id lookups scoped by owner.
    DEFINE INDEX IF NOT EXISTS agent_message_owner_record ON agent_message FIELDS owner_id, record_id;
    DEFINE INDEX IF NOT EXISTS proactive_candidate_owner_record ON proactive_candidate FIELDS owner_id, record_id;
    DEFINE INDEX IF NOT EXISTS phoenix_project_owner_record ON phoenix_project FIELDS owner_id, record_id;
    -- proactive scheduled-run cursor: status IN (...) AND finished_at cursor.
    DEFINE INDEX IF NOT EXISTS scheduled_run_status_finished ON scheduled_run FIELDS status, finished_at;
    -- cross-owner proposed-candidate feed ordered by priority.
    DEFINE INDEX IF NOT EXISTS proactive_candidate_status_priority ON proactive_candidate FIELDS status, priority, created_at;

-- @phoenix-statement

    -- Medium batch: post-filter/sort over an owner partition on growing tables.
    DEFINE INDEX IF NOT EXISTS thread_owner_updated ON thread FIELDS owner_id, updated_at;
    DEFINE INDEX IF NOT EXISTS run_progress_owner_background_created ON run_progress FIELDS owner_id, background_run_id, created_at;
    DEFINE INDEX IF NOT EXISTS run_recovery_owner_run_created ON run_recovery FIELDS owner_id, run_id, created_at;
    DEFINE INDEX IF NOT EXISTS ambiguous_outcome_owner_run_resolution ON ambiguous_outcome FIELDS owner_id, run_id, resolution, created_at;
    DEFINE INDEX IF NOT EXISTS memory_proposal_owner_created ON memory_proposal FIELDS owner_id, created_at, proposal_id;
    DEFINE INDEX IF NOT EXISTS proactive_signal_inbox_owner_updated ON proactive_signal_inbox FIELDS owner_id, updated_at;
    DEFINE INDEX IF NOT EXISTS proactive_notification_outbox_owner_created ON proactive_notification_outbox FIELDS owner_id, created_at;
    -- cross-owner due cursor: state = 'pending' AND due_at <= now.
    DEFINE INDEX IF NOT EXISTS memory_prospective_state_due ON memory_prospective FIELDS state, due_at;
    DEFINE INDEX IF NOT EXISTS memory_belief_owner_belief ON memory_belief FIELDS owner_id, belief_id;
    DEFINE INDEX IF NOT EXISTS memory_working_owner_scope_created ON memory_working FIELDS owner_id, scope, created_at;
    DEFINE INDEX IF NOT EXISTS memory_recall_trace_owner_scope_created ON memory_recall_trace FIELDS owner_id, scope, created_at;
    DEFINE INDEX IF NOT EXISTS memory_conflict_owner_scope_created ON memory_conflict FIELDS owner_id, scope, created_at;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_owner_scope_created ON memory_consolidation FIELDS owner_id, scope, created_at;
    DEFINE INDEX IF NOT EXISTS graph_document_owner_workspace_updated ON graph_document FIELDS owner_id, workspace, updated_at;
    DEFINE INDEX IF NOT EXISTS graph_claim_owner_workspace_created ON graph_claim FIELDS owner_id, workspace, created_at;
    DEFINE INDEX IF NOT EXISTS session_snapshot_owner_session_created ON session_snapshot FIELDS owner_id, session_id, created_at;
    DEFINE INDEX IF NOT EXISTS scheduled_job_owner_created ON scheduled_job FIELDS owner_id, created_at, record_id;
    DEFINE INDEX IF NOT EXISTS scheduled_job_created ON scheduled_job FIELDS created_at, record_id;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_scope_state_created ON phoenix_estop FIELDS scope, state, created_at;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_created_record ON phoenix_estop FIELDS created_at, record_id;

-- @phoenix-statement

    -- phoenix_group names are per-owner, not installation-global: the request
    -- path always resolves (owner_id, name), so the global UNIQUE index was
    -- both too strict across tenants and unable to serve the owner lookup.
    -- The plain name index is kept for the installation-level admin lookup
    -- (`SELECT * FROM phoenix_group WHERE name = $name`).
    REMOVE INDEX IF EXISTS phoenix_group_name ON phoenix_group;
    DEFINE INDEX IF NOT EXISTS phoenix_group_owner_name ON phoenix_group FIELDS owner_id, name UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_name_lookup ON phoenix_group FIELDS name;
    DEFINE INDEX IF NOT EXISTS phoenix_group_owner_created ON phoenix_group FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS phoenix_group_parent_created ON phoenix_group FIELDS parent_id, created_at;
    DEFINE INDEX IF NOT EXISTS phoenix_group_project_created ON phoenix_group FIELDS project_id, created_at;
