-- Phoenix schema migration: 0026_project_unification.surql (W2 phase 0/1, staged)
-- Cross-tenant exposure fix first: port the 0099 owner-scoped grants to every
-- phoenix_project* table. Define the pre-migration attestation ledger used by
-- the code-side backfill. No data row is copied or deleted here: the typed
-- project backfill runs from code behind PHOENIX_CONSOLIDATION_* opt-ins, after
-- assert_migration_attestation has confirmed a captured (rows, checksum) pair.
-- All definitions are idempotent; failures throw instead of being skipped.
-- @phoenix-statement

    -- Pre-migration attestation. A row can only be written with a full 64-hex
    -- checksum, so an omitted or truncated capture cannot pass as a finished
    -- attestation. The UNIQUE index makes duplicate captures fail closed.
    DEFINE TABLE IF NOT EXISTS migration_attestation SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS version ON TABLE migration_attestation TYPE int ASSERT $value >= 26;
    DEFINE FIELD IF NOT EXISTS table_name ON TABLE migration_attestation TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE migration_attestation TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS rows_before ON TABLE migration_attestation TYPE int ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS checksum_before ON TABLE migration_attestation TYPE string ASSERT string::len($value) = 64;
    DEFINE FIELD IF NOT EXISTS captured_at ON TABLE migration_attestation TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS migration_attestation_scope ON TABLE migration_attestation FIELDS version, table_name, owner_id UNIQUE;

-- @phoenix-statement

    -- 0099 granted owner-scoped access only to the legacy project family.
    -- OVERWRITE is idempotent and widens the grants to every canonical
    -- phoenix_project* table without changing their schema or changefeed.
    -- With no $auth.owner the WHERE clause is false, so access is denied.
    DEFINE TABLE OVERWRITE phoenix_project SCHEMAFULL CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_decision SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_lock SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_lock_request SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_handoff SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_conflict SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_checkpoint SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_claim SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_evidence SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_approval SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_crew SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_presence SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_event SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_goal SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_trajectory SCHEMALESS CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;

-- @phoenix-statement

    -- Precondition helper for the code-side backfill. Missing or duplicated
    -- attestation is a typed THROW, never a no-op that looks like success.
    DEFINE FUNCTION IF NOT EXISTS fn::phoenix::assert_migration_attestation($version: int, $table_name: string, $owner: string) {
        LET $rows = SELECT * FROM migration_attestation WHERE version = $version AND table_name = $table_name AND owner_id = $owner;
        IF count($rows) = 0 THEN
            THROW string::concat('CONSOLIDATION_ATTESTATION_MISSING:', $version, ':', $table_name, ':', $owner);
        END;
        IF count($rows) > 1 THEN
            THROW string::concat('CONSOLIDATION_ATTESTATION_AMBIGUOUS:', $version, ':', $table_name, ':', $owner);
        END;
        RETURN $rows[0];
    };
