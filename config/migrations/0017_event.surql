-- Phoenix schema migration: 0017_event.surql (source: EVENT_SCHEMA)
-- @phoenix-statement

    DEFINE EVENT IF NOT EXISTS memory_item_supersedes ON TABLE memory_item
        WHEN $event = 'CREATE' AND $after.key != NONE
        THEN {
            -- A keyed record *is* the current value of that key, so creating one
            -- supersedes the record it replaces. Enforcing the rule here, inside the
            -- same commit as the write that breaks it, means no reader can ever
            -- observe two live records with the same key.
            UPDATE memory_item SET
                state = 'superseded',
                superseded_by = $after.record_id,
                updated_at = time::now()
            WHERE scope = $after.scope
              AND owner_id = $after.owner_id
              AND key = $after.key
              AND state = 'active'
              AND record_id != $after.record_id;
        };
    
-- @phoenix-statement

    DEFINE EVENT IF NOT EXISTS run_event_closes_run ON TABLE run_event
        WHEN $event = 'CREATE' AND $after.kind IN ['completed', 'failed', 'cancelled']
        THEN {
            -- The journal is the source of truth and the run row is a projection of
            -- it, so a terminal event is what closes the run. `run_id` is already a
            -- record, so it is compared against the record id itself. `UPDATE … WHERE`
            -- never creates a record, so a terminal event for a run that has already
            -- been deleted is a no-op rather than a sparse, invalid record.
            UPDATE run SET state = $after.kind, ended_at = time::now(), updated_at = time::now()
            WHERE id = $after.run_id
              AND owner_id = $after.owner_id
              AND state NOT IN ['completed', 'failed', 'cancelled'];
        };
    