-- Phoenix schema migration: 0027_audit_unification.surql (W2 phase 0/1, staged)
-- Backfill the owner-scoped audit_source_cursor from existing
-- (owner_id, source_id) audit rows using MAX(source_sequence). The global
-- audit_cursor:global row is deliberately untouched: it still allocates the
-- monotonic seq used by replay. Both the guard and the backfill are exposed as
-- idempotent definitions; the code-side flag invokes the function only after
-- migration_attestation is captured. Collisions THROW a typed error code.
-- @phoenix-statement

    -- One durable cursor per owner/source. `key` is the same
    -- "{owner_id}::{source_id}" identity used by the repository, and the UNIQUE
    -- index makes a conflicting key fail instead of silently merging tenants.
    DEFINE INDEX IF NOT EXISTS audit_source_cursor_key_unique ON TABLE audit_source_cursor FIELDS key UNIQUE;
    DEFINE FIELD OVERWRITE key ON TABLE audit_source_cursor TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE seq ON TABLE audit_source_cursor TYPE int ASSERT $value >= 0;

-- @phoenix-statement

    DEFINE FUNCTION IF NOT EXISTS fn::phoenix::audit_backfill_source_cursors() {
        -- A '::' inside either component would make two distinct (owner,
        -- source) pairs alias to one cursor key. Reject that before writing.
        LET $ambiguous = SELECT owner_id, source_id FROM audit_event
            WHERE string::contains(owner_id, '::') OR string::contains(source_id, '::')
            GROUP BY owner_id, source_id;
        IF count($ambiguous) > 0 THEN
            THROW 'CONSOLIDATION_COLLISION: audit cursor key component contains the :: delimiter';
        END;
        LET $keys = SELECT string::concat(owner_id, '::', source_id) AS key
            FROM audit_event GROUP BY owner_id, source_id;
        LET $collisions = (SELECT key, count() AS rows FROM $keys GROUP BY key)[WHERE rows > 1];
        IF count($collisions) > 0 THEN
            THROW 'CONSOLIDATION_COLLISION: two audit sources map to one cursor key';
        END;
        LET $maxima = SELECT owner_id, source_id, math::max(source_sequence) AS max_sequence
            FROM audit_event GROUP BY owner_id, source_id;
        -- Deterministic record ids make this safe to re-run. Taking the larger
        -- of the stored cursor and the event maximum never rewinds a sequence.
        FOR $row IN $maxima {
            LET $key = string::concat($row.owner_id, '::', $row.source_id);
            UPSERT type::record('audit_source_cursor', $key) SET
                key = $key,
                seq = IF seq = NONE THEN $row.max_sequence ELSE math::max([seq, $row.max_sequence]) END;
        };
        RETURN count($maxima);
    };
