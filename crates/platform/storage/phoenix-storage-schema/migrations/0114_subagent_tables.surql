-- Phoenix schema migration: 0114_subagent_tables.surql
-- Moves the subagent run/event-journal schema out of the phoenix-subagents
-- plugin's `migrate()` and into the central migration ledger, so one authority
-- owns every durable table.
--
-- Every table is defined with OVERWRITE, not IF NOT EXISTS: deployed databases
-- already created these tables from the plugin (phoenix_subagent_run
-- implicitly, the journal tables explicitly), so an IF NOT EXISTS would leave
-- their old, possibly default-FULL permissions in place. OVERWRITE restates the
-- table options only; fields, indexes and events are separate catalog entries
-- and survive it (verified against the pinned server), so no row or index is
-- lost.
--
-- phoenix_subagent_run stays SCHEMALESS: SubagentRunRecord is a serde JSON
-- document whose nested budget/lineage/result/metadata/spawn_request values
-- and RFC3339 timestamp strings are deliberately open, so typing every field
-- would reject valid DTOs and rows written by earlier builds. The event and
-- cursor tables stay SCHEMAFULL exactly as the plugin defined them
-- (SubagentEvent is stored in one `event` object field).
-- @phoenix-statement

    DEFINE TABLE OVERWRITE phoenix_subagent_run SCHEMALESS PERMISSIONS NONE;
    DEFINE INDEX IF NOT EXISTS phoenix_subagent_run_parent ON TABLE phoenix_subagent_run FIELDS parent_run_id;
    DEFINE INDEX IF NOT EXISTS phoenix_subagent_run_owner ON TABLE phoenix_subagent_run FIELDS owner;
    DEFINE INDEX IF NOT EXISTS phoenix_subagent_run_state ON TABLE phoenix_subagent_run FIELDS state;

-- @phoenix-statement

    DEFINE TABLE OVERWRITE phoenix_subagent_event_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS run ON TABLE phoenix_subagent_event_cursor TYPE record<phoenix_subagent_run>;
    DEFINE FIELD IF NOT EXISTS owner ON TABLE phoenix_subagent_event_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_subagent_event_cursor TYPE number;
    DEFINE INDEX IF NOT EXISTS phoenix_subagent_event_cursor_run ON TABLE phoenix_subagent_event_cursor FIELDS run UNIQUE;

-- @phoenix-statement

    DEFINE TABLE OVERWRITE phoenix_subagent_event SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS run ON TABLE phoenix_subagent_event TYPE record<phoenix_subagent_run>;
    DEFINE FIELD IF NOT EXISTS owner ON TABLE phoenix_subagent_event TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE phoenix_subagent_event TYPE number;
    DEFINE FIELD IF NOT EXISTS event ON TABLE phoenix_subagent_event TYPE object;
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE phoenix_subagent_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS phoenix_subagent_event_run_seq ON TABLE phoenix_subagent_event FIELDS run, seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_subagent_event_owner_run_seq ON TABLE phoenix_subagent_event FIELDS owner, run, seq;
