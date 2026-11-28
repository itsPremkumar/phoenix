-- Phoenix schema migration: 0028_proactive_cursor_unification.surql (W2 phase 0/1, staged)
-- Seed proactive_owner_cursor from the old global proactive_source_cursor rows,
-- one row per owner that actually has events for that source. The global table
-- is read only: this file contains no UPDATE/UPSERT/DELETE against it, so the
-- dual-read window can still compare both sides before 0030 freezes the old
-- cursor. The seeding function is idempotent and never rewinds an existing
-- owner high-water mark.
-- @phoenix-statement

    -- The canonical table and its (source, owner_id) UNIQUE index already come
    -- from 0024; no destructive redefinition is added here.
    DEFINE INDEX IF NOT EXISTS proactive_owner_cursor_owner_source
        ON TABLE proactive_owner_cursor FIELDS owner_id, source UNIQUE;

-- @phoenix-statement

    DEFINE FUNCTION IF NOT EXISTS fn::phoenix::proactive_seed_owner_cursors() {
        LET $globals = SELECT source, last_event_at, last_event_id FROM proactive_source_cursor;
        LET $ambiguous = SELECT source FROM $globals WHERE string::contains(source, '::') GROUP BY source;
        IF count($ambiguous) > 0 THEN
            THROW 'CONSOLIDATION_COLLISION: proactive cursor source contains the :: delimiter';
        END;
        LET $attributable = SELECT VALUE owner_id FROM proactive_signal_inbox GROUP BY owner_id;
        IF count($globals) > 0 AND count($attributable) = 0 THEN
            THROW 'CONSOLIDATION_ATTESTATION_MISSING: global proactive cursors have no owner attribution';
        END;
        FOR $global IN $globals {
            FOR $owner IN (
                SELECT VALUE owner_id FROM proactive_signal_inbox
                WHERE source = $global.source GROUP BY owner_id
            ) {
                LET $key = string::concat($global.source, '::', $owner);
                -- Keep an already-advanced owner cursor intact; only missing
                -- high-water marks inherit the global value.
                UPSERT type::record('proactive_owner_cursor', $key) SET
                    record_id = $key,
                    owner_id = $owner,
                    source = $global.source,
                    last_event_at = IF last_event_at = NONE THEN $global.last_event_at ELSE last_event_at END,
                    last_event_id = IF last_event_id = NONE THEN $global.last_event_id ELSE last_event_id END;
            };
        };
        RETURN count($globals);
    };
