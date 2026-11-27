-- Phoenix schema migration: 0014_graph.surql (source: GRAPH_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_document SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS document_id ON TABLE graph_document TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_document TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_document TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS title ON TABLE graph_document TYPE string;
    DEFINE FIELD IF NOT EXISTS source_kind ON TABLE graph_document TYPE string DEFAULT 'text';
    DEFINE FIELD IF NOT EXISTS source_ref ON TABLE graph_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE graph_document TYPE string;
    DEFINE FIELD IF NOT EXISTS chunk_count ON TABLE graph_document TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS entity_count ON TABLE graph_document TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS relation_count ON TABLE graph_document TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS status ON TABLE graph_document TYPE string DEFAULT 'indexed';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_document TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_document TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_document_scope ON TABLE graph_document FIELDS owner_id, workspace, document_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_chunk SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS chunk_id ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_chunk TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_chunk TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS document_id ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS ordinal ON TABLE graph_chunk TYPE int;
    DEFINE FIELD IF NOT EXISTS text ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS token_estimate ON TABLE graph_chunk TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE graph_chunk TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_chunk TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_chunk_scope ON TABLE graph_chunk FIELDS owner_id, workspace, chunk_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_chunk_document ON TABLE graph_chunk FIELDS document_id, ordinal;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_chunk_fts
        ON TABLE graph_chunk
        FIELDS text
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_chunk_vec SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS chunk_id ON TABLE graph_chunk_vec TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_chunk_vec TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_chunk_vec TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_chunk_vec TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE graph_chunk_vec TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_chunk_vec TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_chunk_vec_hnsw
        ON TABLE graph_chunk_vec
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_entity SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS entity_id ON TABLE graph_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_entity TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_entity TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS name ON TABLE graph_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS normalized_name ON TABLE graph_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_type ON TABLE graph_entity TYPE string DEFAULT 'unknown';
    DEFINE FIELD IF NOT EXISTS description ON TABLE graph_entity TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS source_chunk_ids ON TABLE graph_entity TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS source_count ON TABLE graph_entity TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS degree ON TABLE graph_entity TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS pagerank ON TABLE graph_entity TYPE float DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS community_id ON TABLE graph_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS valid_from ON TABLE graph_entity TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_to ON TABLE graph_entity TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE graph_entity TYPE string
        VALUE string::concat(name, ' ', entity_type, ' ', description);
    // The MCP memory-substrate resolver writes these from
    // company_project_recall.rs; without them the SCHEMAFULL table rejects
    // every resolved-entity CREATE/UPDATE.
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE graph_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS canonical_name ON TABLE graph_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE graph_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS aliases ON TABLE graph_entity TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE graph_entity TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_entity TYPE option<array<float>>;
    DEFINE INDEX IF NOT EXISTS graph_entity_scope ON TABLE graph_entity FIELDS owner_id, workspace, entity_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_entity_name ON TABLE graph_entity FIELDS owner_id, workspace, normalized_name UNIQUE;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_entity_fts
        ON TABLE graph_entity
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_entity_vec SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS entity_id ON TABLE graph_entity_vec TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_entity_vec TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_entity_vec TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_entity_vec TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE graph_entity_vec TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_entity_vec TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_entity_vec_hnsw
        ON TABLE graph_entity_vec
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_rel TYPE RELATION IN graph_entity OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS relation_id ON TABLE graph_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_rel TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_rel TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE graph_rel TYPE string DEFAULT 'related';
    DEFINE FIELD IF NOT EXISTS fact ON TABLE graph_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS weight ON TABLE graph_rel TYPE float DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE graph_rel TYPE float DEFAULT 0.5;
    DEFINE FIELD IF NOT EXISTS polarity ON TABLE graph_rel TYPE string DEFAULT 'positive';
    DEFINE FIELD IF NOT EXISTS source_chunk_ids ON TABLE graph_rel TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS source_count ON TABLE graph_rel TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS valid_at ON TABLE graph_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS invalid_at ON TABLE graph_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS expired_at ON TABLE graph_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_rel TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_rel TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_rel_scope ON TABLE graph_rel FIELDS owner_id, workspace, relation_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_rel_out ON TABLE graph_rel FIELDS out;
    DEFINE INDEX IF NOT EXISTS graph_rel_in ON TABLE graph_rel FIELDS in;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_rel_fts
        ON TABLE graph_rel
        FIELDS fact
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_rel_vec SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS relation_id ON TABLE graph_rel_vec TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_rel_vec TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_rel_vec TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE graph_rel_vec TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE graph_rel_vec TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_rel_vec TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_rel_vec_hnsw
        ON TABLE graph_rel_vec
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_claim SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS claim_id ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_claim TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_claim TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS subject_id ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS object_id ON TABLE graph_claim TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS claim_text ON TABLE graph_claim TYPE string;
    DEFINE FIELD IF NOT EXISTS claim_type ON TABLE graph_claim TYPE string DEFAULT 'fact';
    DEFINE FIELD IF NOT EXISTS status ON TABLE graph_claim TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS source_chunk_id ON TABLE graph_claim TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_claim TYPE datetime;
    DEFINE INDEX IF NOT EXISTS graph_claim_scope ON TABLE graph_claim FIELDS owner_id, workspace, claim_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_mentions TYPE RELATION IN graph_chunk OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_mentions TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_mentions TYPE string DEFAULT 'default';
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_mentions_out ON TABLE graph_mentions FIELDS out;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_community SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS community_id ON TABLE graph_community TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_community TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_community TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS level ON TABLE graph_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE graph_community TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS title ON TABLE graph_community TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE graph_community TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS report ON TABLE graph_community TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS rank ON TABLE graph_community TYPE float DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS node_count ON TABLE graph_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS edge_count ON TABLE graph_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS member_ids ON TABLE graph_community TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_community TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE graph_community TYPE datetime;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE graph_community TYPE string
        VALUE string::concat(title, ' ', summary);
    DEFINE INDEX IF NOT EXISTS graph_community_scope ON TABLE graph_community FIELDS owner_id, workspace, community_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS graph_community_level ON TABLE graph_community FIELDS owner_id, workspace, level;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS graph_community_fts
        ON TABLE graph_community
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose
        BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_member TYPE RELATION IN graph_community OUT graph_entity;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_member TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_member TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS level ON TABLE graph_member TYPE int DEFAULT 0;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS graph_query_trace SCHEMAFULL
        CHANGEFEED 3d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS trace_id ON TABLE graph_query_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE graph_query_trace TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE graph_query_trace TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS mode ON TABLE graph_query_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS query ON TABLE graph_query_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE graph_query_trace TYPE int;
    DEFINE FIELD IF NOT EXISTS candidates ON TABLE graph_query_trace TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE graph_query_trace TYPE datetime;
    