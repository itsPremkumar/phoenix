-- Phoenix schema migration: 0105_memory_fact_schemafull.surql
-- Replaces the boot-time `migrate_memory_fact_schemafull` repair with a
-- ledgered migration: the same preconditions run exactly once instead of on
-- every boot.
-- @phoenix-statement

    -- Guard: only a SCHEMALESS table is touched, and a table that already has
    -- rows fails closed instead of being converted (the historical repair
    -- refused to drop them). INFO FOR DB returns the table definition as a
    -- string on this server version. The two IFs are deliberately not nested:
    -- SurrealQL rejects an IF statement inside another IF's block.
    LET $memory_fact_definition = (INFO FOR DB).tables.memory_fact;
    LET $memory_fact_rows = IF $memory_fact_definition != NONE
        THEN (SELECT count() AS total FROM memory_fact GROUP ALL)[0].total ?? 0
        ELSE 0
        END;
    IF $memory_fact_definition != NONE
        AND !string::contains(<string>$memory_fact_definition, 'SCHEMAFULL')
        AND $memory_fact_rows > 0 THEN
        THROW 'MEMORY_FACT_SCHEMALESS_WITH_ROWS: memory_fact is SCHEMALESS but holds rows; Phoenix will not drop them. Migrate the table explicitly, then start Phoenix again.';
    END;
    -- OVERWRITE only the table definition: fields, indexes and events are
    -- separate catalog entries and survive it (verified against the pinned
    -- server), so no owner-token DDL is repeated here and no row is removed.
    IF $memory_fact_definition != NONE
        AND !string::contains(<string>$memory_fact_definition, 'SCHEMAFULL') THEN
        DEFINE TABLE OVERWRITE memory_fact TYPE RELATION IN memory_entity OUT memory_entity SCHEMAFULL
            CHANGEFEED 30d
            PERMISSIONS NONE;
    END;
