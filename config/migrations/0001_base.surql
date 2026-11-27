-- Phoenix schema migration: 0001_base.surql (source: SCHEMA)
-- @phoenix-statement

    DEFINE ANALYZER IF NOT EXISTS phoenix_prose
        TOKENIZERS blank, class
        FILTERS lowercase, ascii
    
-- @phoenix-statement

    DEFINE ANALYZER IF NOT EXISTS memory_text_analyzer
        TOKENIZERS blank, class
        FILTERS lowercase, snowball(english)
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS phoenix_meta SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS key ON TABLE phoenix_meta TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE phoenix_meta TYPE option<string>;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS session_peer SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS working_directory ON TABLE session_peer TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS machine_id ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS mode ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS inbox_bound ON TABLE session_peer TYPE bool;
    DEFINE FIELD IF NOT EXISTS last_seen_at ON TABLE session_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE session_peer TYPE string;
    DEFINE INDEX IF NOT EXISTS session_peer_name ON TABLE session_peer COLUMNS name UNIQUE;
    DEFINE INDEX IF NOT EXISTS session_peer_session ON TABLE session_peer COLUMNS session_id;
    DEFINE TABLE IF NOT EXISTS session_message SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS from_session_id ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS to_session_id ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS from_name ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS to_name ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE session_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS sender_machine ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE session_message TYPE string;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE session_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE session_message TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS session_message_inbox ON TABLE session_message COLUMNS to_session_id, created_at;
    DEFINE INDEX IF NOT EXISTS session_message_status ON TABLE session_message COLUMNS to_session_id, status;
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE session_peer TYPE string DEFAULT '__PHOENIX_OWNER__';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE session_message TYPE string DEFAULT '__PHOENIX_OWNER__';
    DEFINE FIELD IF NOT EXISTS transcript_message_id ON TABLE session_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS transcript_run_id ON TABLE session_message TYPE option<string>;
    DEFINE INDEX OVERWRITE session_peer_name ON TABLE session_peer COLUMNS owner_id, name UNIQUE;
    DEFINE INDEX IF NOT EXISTS session_message_owner_inbox ON TABLE session_message COLUMNS owner_id, to_session_id, status;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS phoenix_project SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS constitution ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS phase ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_project TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS folder ON TABLE phoenix_project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS presentation ON TABLE phoenix_project TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_project_owner_name ON TABLE phoenix_project COLUMNS owner_id, name UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_project_owner_created ON TABLE phoenix_project COLUMNS owner_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS phoenix_peer_identity SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE phoenix_peer_identity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS addresses ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS transport_state ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_peer_identity TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_peer_identity TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_identity_owner_id ON TABLE phoenix_peer_identity COLUMNS owner_id, record_id UNIQUE;
    DEFINE TABLE IF NOT EXISTS phoenix_peer_invite SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS code ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS suggested_name ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS created_by ON TABLE phoenix_peer_invite TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_peer_invite TYPE string;
    DEFINE FIELD IF NOT EXISTS accepted_by ON TABLE phoenix_peer_invite TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS accepted_at ON TABLE phoenix_peer_invite TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_invite_owner_code ON TABLE phoenix_peer_invite COLUMNS owner_id, code UNIQUE;
    DEFINE TABLE IF NOT EXISTS phoenix_peer_pairing SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS hide_from_ui ON TABLE phoenix_peer_pairing TYPE bool;
    DEFINE FIELD IF NOT EXISTS paired_at ON TABLE phoenix_peer_pairing TYPE string;
    DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE phoenix_peer_pairing TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS conversation_owner_id ON TABLE phoenix_peer_pairing TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS inbound_token_hash ON TABLE phoenix_peer_pairing TYPE option<string>;
    // Versioned AES-256-GCM envelope for the shared bearer, kept only for outbound
    // delivery. Plaintext is never returned by PeerPairingRow or any route body.
    DEFINE FIELD IF NOT EXISTS outbound_token ON TABLE phoenix_peer_pairing TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_pairing_owner_peer ON TABLE phoenix_peer_pairing COLUMNS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_pairing_owner_token ON TABLE phoenix_peer_pairing COLUMNS owner_id, inbound_token_hash;
    DEFINE TABLE IF NOT EXISTS phoenix_peer_receipt SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS to_peer_id ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE phoenix_peer_receipt TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_peer_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_peer_receipt TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_peer_receipt_owner_message_peer ON TABLE phoenix_peer_receipt COLUMNS owner_id, message_id, to_peer_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_item SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_item TYPE string;
    DEFINE FIELD IF NOT EXISTS memory_type ON TABLE memory_item TYPE string
        ASSERT $value IN [
            'working','episodic','semantic','procedural','prospective',
            'short_term','long_term','conversational','summary','goal','task',
            'preference','project','workspace','agent','shared','knowledge',
            'temporal','event','sensory','parametric','reflective','note','declarative'
        ];
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_item TYPE string DEFAULT 'semantic';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_item TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_item TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_item TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tags ON TABLE memory_item TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS source_kind ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source_ref ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS importance ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS uncertainty ON TABLE memory_item TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS affect ON TABLE memory_item TYPE object
        DEFAULT { valence: 0, arousal: 0, label: 'neutral' };
    DEFINE FIELD IF NOT EXISTS affect.valence ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS affect.arousal ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS affect.label ON TABLE memory_item TYPE string DEFAULT 'neutral';
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_item TYPE string DEFAULT 'active'
        ASSERT $value IN [
            'active','dormant','superseded','refuted','expired','archived','candidate'
        ];
    DEFINE FIELD IF NOT EXISTS provenance ON TABLE memory_item TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS valid_from ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_to ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS observed_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS accessed_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS access_count ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_item TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_reinforced_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_item TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_item TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_item TYPE option<object> FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE memory_item TYPE string
        VALUE string::concat(content, ' ', summary, ' ', array::join(tags, ' '));
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_episodic SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_episodic TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_episodic TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_episodic TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS trace ON TABLE memory_episodic TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_episodic TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE memory_episodic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS strength ON TABLE memory_episodic TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS sources ON TABLE memory_episodic TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_episodic TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_episodic TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_episodic_scope ON TABLE memory_episodic FIELDS owner_id, scope, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_semantic SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_semantic TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_semantic TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_semantic TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_semantic TYPE string;
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE memory_semantic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS object ON TABLE memory_semantic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_semantic TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_semantic TYPE string DEFAULT 'asserted';
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_semantic TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS sources ON TABLE memory_semantic TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_semantic TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_semantic TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_semantic TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS memory_semantic_scope ON TABLE memory_semantic FIELDS owner_id, scope, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS semantic_memory_conflict SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS evidence_id ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS record_a ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS record_b ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE semantic_memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE semantic_memory_conflict TYPE datetime;
    DEFINE INDEX IF NOT EXISTS semantic_memory_conflict_evidence ON TABLE semantic_memory_conflict FIELDS owner_id, evidence_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS semantic_memory_conflict_scope_created ON TABLE semantic_memory_conflict FIELDS owner_id, scope, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_procedural SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_procedural TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_procedural TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_procedural TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS skill_id ON TABLE memory_procedural TYPE string;
    DEFINE FIELD IF NOT EXISTS title ON TABLE memory_procedural TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE memory_procedural TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_procedural TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_procedural TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_procedural TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_procedural TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_procedural_skill ON TABLE memory_procedural FIELDS owner_id, scope, skill_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_working SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_working TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_working TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE memory_working TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_working TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_working TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_working_key ON TABLE memory_working FIELDS owner_id, scope, task_id, key UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_prospective SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_prospective TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_prospective TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_prospective TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS intent ON TABLE memory_prospective TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_prospective TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS trigger ON TABLE memory_prospective TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE memory_prospective TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS source_id ON TABLE memory_prospective TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_prospective TYPE datetime;
    DEFINE FIELD IF NOT EXISTS completed_at ON TABLE memory_prospective TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_prospective_scope ON TABLE memory_prospective FIELDS owner_id, scope, state;
    DEFINE INDEX IF NOT EXISTS memory_prospective_proactive_due_v2 ON TABLE memory_prospective FIELDS owner_id, state, due_at;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS memory_item_fts
        ON TABLE memory_item
        FIELDS search_text
        FULLTEXT ANALYZER phoenix_prose
        BM25
        HIGHLIGHTS;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS memory_item_scope ON TABLE memory_item FIELDS scope, memory_type;
    DEFINE INDEX IF NOT EXISTS memory_item_owner ON TABLE memory_item FIELDS owner_id;
    DEFINE INDEX IF NOT EXISTS memory_item_key ON TABLE memory_item FIELDS scope, key;
    DEFINE INDEX IF NOT EXISTS memory_item_expiry ON TABLE memory_item FIELDS expires_at;
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS project ON TABLE memory_item TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS memory_item_text_search
        ON TABLE memory_item
        FIELDS content
        FULLTEXT ANALYZER memory_text_analyzer
        BM25;
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS pillar ON TABLE memory_item TYPE string DEFAULT 'experiential'
        ASSERT $value IN [
            'authoritative','experiential','elaboration','reflection','consolidation'
        ];
    // `category` gained the three substrate categories `procedural` (executable
    // skill rows), `case` (problem->solution reuse) and `summary` (hierarchical
    // summary nodes) on top of plan §2.1's six. The `OVERWRITE` only *widens* the
    // accepted set — every previously valid category stays valid — which is the
    // same additive treatment the `state` field below already has.
    DEFINE FIELD OVERWRITE category ON TABLE memory_item TYPE string DEFAULT 'knowledge'
        ASSERT $value IN [
            'episodic','identity','knowledge','context','instructions','uncertainty',
            'procedural','case','summary'
        ];
    DEFINE FIELD IF NOT EXISTS trust ON TABLE memory_item TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS asserted_at ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_until ON TABLE memory_item TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS supersedes ON TABLE memory_item TYPE option<record>;
    DEFINE FIELD IF NOT EXISTS source_span ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS about ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD OVERWRITE state ON TABLE memory_item TYPE string DEFAULT 'active'
        ASSERT $value IN [
            'active','dormant','superseded','refuted','expired','archived','candidate',
            'uncertain','forgotten','derived'
        ];
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS memory_item_substrate
        ON TABLE memory_item FIELDS owner_id, pillar, category, state;
    DEFINE INDEX IF NOT EXISTS memory_item_valid_until
        ON TABLE memory_item FIELDS valid_until;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS session SCHEMAFULL PERMISSIONS NONE;
    DEFINE TABLE IF NOT EXISTS recalled TYPE RELATION IN session OUT memory_item
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS at ON TABLE recalled TYPE datetime;
    DEFINE FIELD IF NOT EXISTS query ON TABLE recalled TYPE string;
    DEFINE FIELD IF NOT EXISTS rank ON TABLE recalled TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE recalled TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE recalled TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS recalled_out ON TABLE recalled FIELDS out, at;
    DEFINE INDEX IF NOT EXISTS recalled_in ON TABLE recalled FIELDS in;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS uncertain_about TYPE RELATION IN memory_item OUT memory_item
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE uncertain_about TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE uncertain_about TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE uncertain_about TYPE datetime;
    DEFINE INDEX IF NOT EXISTS uncertain_about_out ON TABLE uncertain_about FIELDS out;
    DEFINE INDEX IF NOT EXISTS uncertain_about_in ON TABLE uncertain_about FIELDS in;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_vector SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_vector TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_vector TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_vector TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_vector TYPE array<float>;
    DEFINE FIELD IF NOT EXISTS embedding_dim ON TABLE memory_vector TYPE int;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE memory_vector TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content_hash ON TABLE memory_vector TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_vector TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS memory_vector_hnsw
        ON TABLE memory_vector
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_rel TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_rel TYPE string DEFAULT 'related';
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_rel TYPE string;
    DEFINE FIELD IF NOT EXISTS weight ON TABLE memory_rel TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_rel TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS valid_from ON TABLE memory_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS valid_to ON TABLE memory_rel TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_rel TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS memory_rel_out ON TABLE memory_rel FIELDS out, kind;
    DEFINE INDEX IF NOT EXISTS memory_rel_in ON TABLE memory_rel FIELDS in, kind;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_recall_trace SCHEMAFULL
        CHANGEFEED 3d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS trace_id ON TABLE memory_recall_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_recall_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_recall_trace TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS query ON TABLE memory_recall_trace TYPE string;
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE memory_recall_trace TYPE string
        ASSERT $value IN ['lexical','vector','hybrid','fallback'];
    DEFINE FIELD IF NOT EXISTS tiers ON TABLE memory_recall_trace TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS hits ON TABLE memory_recall_trace TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS candidates ON TABLE memory_recall_trace TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS signals ON TABLE memory_recall_trace TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS duration_us ON TABLE memory_recall_trace TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_recall_trace TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS memory_recall_trace_scope ON TABLE memory_recall_trace FIELDS scope;
    DEFINE INDEX IF NOT EXISTS memory_recall_trace_created ON TABLE memory_recall_trace FIELDS created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_proposal SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_proposal TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tags ON TABLE memory_proposal TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_proposal TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_proposal TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE memory_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS source_ids ON TABLE memory_proposal TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_proposal TYPE datetime;
    DEFINE FIELD IF NOT EXISTS proposal_json ON TABLE memory_proposal TYPE option<string>;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_conflict SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS conflict_id ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_conflict TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS left_id ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS right_id ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE memory_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS record_a ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS record_b ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE memory_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved ON TABLE memory_conflict TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS kept_id ON TABLE memory_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_conflict TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE memory_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_conflict TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE memory_conflict TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_conflict_id ON TABLE memory_conflict FIELDS conflict_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_conflict_scope_status ON TABLE memory_conflict FIELDS scope, status;
    DEFINE INDEX IF NOT EXISTS memory_conflict_owner_scope ON TABLE memory_conflict FIELDS owner_id, scope;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_consolidation SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS plan ON TABLE memory_consolidation TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_consolidation TYPE string
        ASSERT $value IN ['pending', 'applied', 'rejected'];
    DEFINE FIELD IF NOT EXISTS note ON TABLE memory_consolidation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_consolidation TYPE datetime;
    DEFINE FIELD IF NOT EXISTS applied_at ON TABLE memory_consolidation TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_proposal_id
        ON TABLE memory_consolidation FIELDS proposal_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_scope_status
        ON TABLE memory_consolidation FIELDS scope, status;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_owner_scope
        ON TABLE memory_consolidation FIELDS owner_id, scope;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_created
        ON TABLE memory_consolidation FIELDS created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_consolidation_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_consolidation_event TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_tier ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS to_tier ON TABLE memory_consolidation_event TYPE string;
    DEFINE FIELD IF NOT EXISTS moved ON TABLE memory_consolidation_event TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE memory_consolidation_event TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_consolidation_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_consolidation_event_scope
        ON TABLE memory_consolidation_event FIELDS scope, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_preference SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS preference_id ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_preference TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE memory_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS category ON TABLE memory_preference TYPE string DEFAULT 'general';
    DEFINE FIELD IF NOT EXISTS sensitivity ON TABLE memory_preference TYPE string DEFAULT 'normal';
    DEFINE FIELD IF NOT EXISTS consent ON TABLE memory_preference TYPE string DEFAULT 'granted';
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_preference TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS source_kind ON TABLE memory_preference TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source_ref ON TABLE memory_preference TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_preference TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_preference TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_preference TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_preference_key
        ON TABLE memory_preference FIELDS owner_id, scope, subject, key UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_preference_policy
        ON TABLE memory_preference FIELDS owner_id, scope, sensitivity, consent;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_summary SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS summary_id ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_summary TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE memory_summary TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_summary TYPE string;
    DEFINE FIELD IF NOT EXISTS covers_from ON TABLE memory_summary TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS covers_to ON TABLE memory_summary TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message_count ON TABLE memory_summary TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS source_ids ON TABLE memory_summary TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_summary TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_summary_scope
        ON TABLE memory_summary FIELDS owner_id, scope, created_at;
    DEFINE INDEX IF NOT EXISTS memory_summary_thread
        ON TABLE memory_summary FIELDS owner_id, thread_id;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_belief SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS belief_id ON TABLE memory_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_belief TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS proposition ON TABLE memory_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_belief TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_belief TYPE string DEFAULT 'held';
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE memory_belief TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS contra_evidence ON TABLE memory_belief TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE memory_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_belief TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_belief TYPE datetime;
    DEFINE FIELD IF NOT EXISTS revised_at ON TABLE memory_belief TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_belief_scope
        ON TABLE memory_belief FIELDS owner_id, scope, status;
    DEFINE INDEX IF NOT EXISTS memory_belief_subject
        ON TABLE memory_belief FIELDS owner_id, scope, subject;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_experience SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS experience_id ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_experience TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS situation ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE memory_experience TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE memory_experience TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_experience TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_experience TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS min_evidence ON TABLE memory_experience TYPE int DEFAULT 2;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE memory_experience TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_experience TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_experience TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE memory_experience TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_experience_scope
        ON TABLE memory_experience FIELDS owner_id, scope, enabled;
    DEFINE INDEX IF NOT EXISTS memory_experience_situation
        ON TABLE memory_experience FIELDS owner_id, scope, situation;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_lifecycle SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS policy_id ON TABLE memory_lifecycle TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_lifecycle TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_lifecycle TYPE string;
    DEFINE FIELD IF NOT EXISTS retention_days ON TABLE memory_lifecycle TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS max_items ON TABLE memory_lifecycle TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS decay ON TABLE memory_lifecycle TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_lifecycle TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_lifecycle_owner_kind
        ON TABLE memory_lifecycle FIELDS owner_id, kind UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_parametric_registry SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_parametric_registry TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_parametric_registry TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_parametric_registry TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS project ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model_id ON TABLE memory_parametric_registry TYPE string;
    DEFINE FIELD IF NOT EXISTS model_name ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS base_model ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS training_method ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS dataset_ref ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS trained_at ON TABLE memory_parametric_registry TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS repo_ref ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notes ON TABLE memory_parametric_registry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_parametric_registry TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_parametric_registry TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_parametric_registry_model
        ON TABLE memory_parametric_registry FIELDS owner_id, scope, model_id UNIQUE;
    