-- Phoenix schema migration: 0020_surrealdb4_agentic.surql (source: SURREALDB4_AGENTIC_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS changefeed_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS consumer_id ON TABLE changefeed_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS table_name ON TABLE changefeed_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS last_versionstamp ON TABLE changefeed_cursor TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE changefeed_cursor TYPE datetime;
    DEFINE INDEX IF NOT EXISTS changefeed_cursor_unique
        ON TABLE changefeed_cursor FIELDS consumer_id, table_name UNIQUE;
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS search_text ON TABLE phoenix_company_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE phoenix_company_document TYPE option<array<float>>;
    DEFINE INDEX IF NOT EXISTS phoenix_company_doc_fts
        ON TABLE phoenix_company_document
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS phoenix_company_doc_diskann
        ON TABLE phoenix_company_document
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F32;
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS search_text ON TABLE project_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE project_decision TYPE option<array<float>>;
    DEFINE INDEX IF NOT EXISTS project_decision_fts
        ON TABLE project_decision
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS project_decision_diskann
        ON TABLE project_decision
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F32;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_item_archive SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_item_archive TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_item_archive TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_item_archive TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_item_archive TYPE string;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_item_archive TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE memory_item_archive TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_item_archive_record
        ON TABLE memory_item_archive FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_item_archive_fts
        ON TABLE memory_item_archive
        FIELDS content
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_item_archive_diskann
        ON TABLE memory_item_archive
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F16;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS decision_grounded_in TYPE RELATION IN project_decision OUT memory_item;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE decision_grounded_in TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS role ON TABLE decision_grounded_in TYPE string DEFAULT 'evidence';
    DEFINE FIELD IF NOT EXISTS at ON TABLE decision_grounded_in TYPE datetime;
    DEFINE INDEX IF NOT EXISTS decision_grounded_in_in ON TABLE decision_grounded_in FIELDS in;
    DEFINE INDEX IF NOT EXISTS decision_grounded_in_out ON TABLE decision_grounded_in FIELDS out;

    DEFINE TABLE IF NOT EXISTS handoff_grounded_in TYPE RELATION IN project_handoff OUT memory_item;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE handoff_grounded_in TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS role ON TABLE handoff_grounded_in TYPE string DEFAULT 'context';
    DEFINE FIELD IF NOT EXISTS at ON TABLE handoff_grounded_in TYPE datetime;
    DEFINE INDEX IF NOT EXISTS handoff_grounded_in_in ON TABLE handoff_grounded_in FIELDS in;
    DEFINE INDEX IF NOT EXISTS handoff_grounded_in_out ON TABLE handoff_grounded_in FIELDS out;

    DEFINE TABLE IF NOT EXISTS company_doc_memory TYPE RELATION IN phoenix_company_document OUT memory_item;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE company_doc_memory TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS role ON TABLE company_doc_memory TYPE string DEFAULT 'source';
    DEFINE FIELD IF NOT EXISTS at ON TABLE company_doc_memory TYPE datetime;
    DEFINE INDEX IF NOT EXISTS company_doc_memory_in ON TABLE company_doc_memory FIELDS in;
    DEFINE INDEX IF NOT EXISTS company_doc_memory_out ON TABLE company_doc_memory FIELDS out;
    
-- @phoenix-statement

    DEFINE FUNCTION IF NOT EXISTS fn::memory::hybrid_score(
        $vec_sim: number,
        $bm25: number,
        $graph_deg: number,
        $confidence: number,
        $trust: number
    ) {
        LET $v = math::max([0.0, math::min([1.0, $vec_sim])]);
        LET $t = math::max([0.0, math::min([1.0, $bm25 / (1.0 + $bm25)])]);
        LET $g = math::min([1.0, $graph_deg / 3.0]);
        LET $base = (0.6 * $v) + (0.3 * $t) + (0.1 * $g);
        LET $prior = 0.5 + (0.25 * $confidence) + (0.25 * $trust);
        RETURN math::min([1.0, $base * $prior]);
    };
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS is_currently_valid ON TABLE memory_item
        COMPUTED (state = 'active' AND (valid_until = NONE OR valid_until > time::now()));
    DEFINE FIELD IF NOT EXISTS live_recency ON TABLE memory_item
        COMPUTED fn::memory::recency(updated_at, 14);
    DEFINE FIELD IF NOT EXISTS evidence_count ON TABLE project_decision
        COMPUTED array::len(->decision_grounded_in);
    
-- @phoenix-statement

    -- The phoenix_local_files bucket is defined at runtime by
    -- bucket_store::ensure_bucket() with the durable `file:` backend selected
    -- by PHOENIX_BUCKET_DIR. It is deliberately not created here with the
    -- non-durable "memory" backend, which would lose files on restart.
    DEFINE FIELD IF NOT EXISTS file_ref ON TABLE thread_artifact TYPE option<file<phoenix_local_files>>;
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_community TYPE option<array<float>>;
    DEFINE INDEX IF NOT EXISTS graph_community_diskann
        ON TABLE graph_community
        FIELDS embedding
        DISKANN DIMENSION 384 DIST COSINE TYPE F16;

    DEFINE TABLE IF NOT EXISTS graph_entity_uncertain TYPE RELATION IN graph_entity OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_entity_uncertain TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS similarity ON TABLE graph_entity_uncertain TYPE float DEFAULT 0.8;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE graph_entity_uncertain TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS at ON TABLE graph_entity_uncertain TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_entity_uncertain_in ON TABLE graph_entity_uncertain FIELDS in;
    