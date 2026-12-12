-- Phoenix schema migration: 0115_swarm_tables.surql
-- Moves the phoenix_swarm_* durable-store schema out of the phoenix-swarm
-- plugin's `migrate()` and into the central migration ledger, so one authority
-- owns every durable table.
--
-- Every table is defined with OVERWRITE, not IF NOT EXISTS: deployed databases
-- already created these tables from the plugin with default permissions, so an
-- IF NOT EXISTS would leave that posture in place. OVERWRITE restates the table
-- options only; fields, indexes and events are separate catalog entries and
-- survive it (verified against the pinned server), so no row or index is lost.
--
-- Every table stays SCHEMALESS: the swarm DTOs (Credential, WorkerSession,
-- TaskLease, PeerMessage, SwarmEvent, BlackboardNote, PlanProposal) are open
-- serde documents, and the prior plugin definitions were schemaless too. The
-- only change is the explicit PERMISSIONS NONE posture. The plugin's
-- schema-version record keeps its own table so its downgrade guard still reads
-- the same location; the ledger no longer writes rows into it.
-- @phoenix-statement

    DEFINE TABLE OVERWRITE phoenix_swarm_credential SCHEMALESS PERMISSIONS NONE;
    DEFINE TABLE OVERWRITE phoenix_swarm_session SCHEMALESS PERMISSIONS NONE;
    DEFINE TABLE OVERWRITE phoenix_swarm_task_lease SCHEMALESS PERMISSIONS NONE;
    DEFINE TABLE OVERWRITE phoenix_swarm_message SCHEMALESS PERMISSIONS NONE;
    DEFINE TABLE OVERWRITE phoenix_swarm_swarm_event SCHEMALESS PERMISSIONS NONE;
    DEFINE TABLE OVERWRITE phoenix_swarm_note SCHEMALESS PERMISSIONS NONE;
    DEFINE TABLE OVERWRITE phoenix_swarm_proposal SCHEMALESS PERMISSIONS NONE;

-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS phoenix_swarm_cred_swarm ON TABLE phoenix_swarm_credential FIELDS swarm_id;
    DEFINE INDEX IF NOT EXISTS phoenix_swarm_sess_worker ON TABLE phoenix_swarm_session FIELDS swarm_id, worker_id;
    DEFINE INDEX IF NOT EXISTS phoenix_swarm_lease_task ON TABLE phoenix_swarm_task_lease FIELDS task_id;
    DEFINE INDEX IF NOT EXISTS phoenix_swarm_event_seq ON TABLE phoenix_swarm_swarm_event FIELDS seq;
    DEFINE INDEX IF NOT EXISTS phoenix_swarm_event_swarm_seq ON TABLE phoenix_swarm_swarm_event FIELDS swarm_id, seq;
    DEFINE INDEX IF NOT EXISTS phoenix_swarm_note_swarm ON TABLE phoenix_swarm_note FIELDS swarm_id;
    DEFINE INDEX IF NOT EXISTS phoenix_swarm_prop_swarm ON TABLE phoenix_swarm_proposal FIELDS swarm_id;

-- @phoenix-statement

    DEFINE TABLE OVERWRITE phoenix_swarm_schema_version SCHEMALESS PERMISSIONS NONE;
