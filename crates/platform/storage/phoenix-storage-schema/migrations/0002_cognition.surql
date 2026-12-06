-- Phoenix schema migration: 0002_cognition.surql (source: COGNITION_SCHEMA)
-- @phoenix-statement

    DEFINE FUNCTION IF NOT EXISTS fn::memory::recency($observed: datetime, $half_life_days: number) {
        RETURN math::pow(0.5, (time::unix(time::now()) - time::unix($observed)) / 86400.0 / $half_life_days);
    };
    
-- @phoenix-statement

    DEFINE FUNCTION IF NOT EXISTS fn::memory::stream_score($recency: number, $importance: number, $relevance: number, $w_recency: number, $w_importance: number, $w_relevance: number) {
        RETURN $w_recency * $recency + $w_importance * $importance + $w_relevance * $relevance;
    };
    
-- @phoenix-statement

    DEFINE FUNCTION IF NOT EXISTS fn::memory::ebbinghaus($stability_days: number, $last_reinforced: datetime, $now: datetime) {
        RETURN math::pow(0.5, (time::unix($now) - time::unix($last_reinforced)) / 86400.0 / $stability_days);
    };
    
-- @phoenix-statement

    DEFINE FUNCTION IF NOT EXISTS fn::memory::affect_bias($score: number, $item_valence: number, $mood_valence: number, $bias: number) {
        RETURN $score * (1.0 - $bias + $bias * (1.0 - math::abs($item_valence - $mood_valence) / 2.0));
    };
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_entity SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_entity TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_entity TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS name ON TABLE memory_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS name_normalized ON TABLE memory_entity TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_type ON TABLE memory_entity TYPE string
        ASSERT $value IN ['user','agent','bot','project','tool','file','concept','organization','location','event','other'];
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS attributes ON TABLE memory_entity TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS aliases ON TABLE memory_entity TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS observation_count ON TABLE memory_entity TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_entity TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_entity TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS embedding_model ON TABLE memory_entity TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS first_seen_at ON TABLE memory_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_seen_at ON TABLE memory_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_entity TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_entity TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_entity_name ON TABLE memory_entity FIELDS owner_id, scope, name_normalized UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_entity_type ON TABLE memory_entity FIELDS owner_id, scope, entity_type;
    DEFINE INDEX IF NOT EXISTS memory_entity_last_seen ON TABLE memory_entity FIELDS owner_id, scope, last_seen_at;
    DEFINE INDEX IF NOT EXISTS memory_entity_fts
        ON TABLE memory_entity FIELDS name_normalized
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_entity_hnsw
        ON TABLE memory_entity FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_fact TYPE RELATION IN memory_entity OUT memory_entity SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS fact_id ON TABLE memory_fact TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_fact TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_fact TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_fact TYPE string DEFAULT 'related'
        ASSERT $value IN ['related','causes','part_of','prefers','owns','located_in','works_on','precedes','contradicts','supports'];
    DEFINE FIELD IF NOT EXISTS fact_text ON TABLE memory_fact TYPE string;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE memory_fact TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS t_valid ON TABLE memory_fact TYPE datetime;
    DEFINE FIELD IF NOT EXISTS t_invalid ON TABLE memory_fact TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS observed_at ON TABLE memory_fact TYPE datetime;
    DEFINE FIELD IF NOT EXISTS invalidated_by ON TABLE memory_fact TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source_refs ON TABLE memory_fact TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS weight ON TABLE memory_fact TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE memory_fact TYPE object FLEXIBLE DEFAULT {};
    DEFINE INDEX IF NOT EXISTS memory_fact_in ON TABLE memory_fact FIELDS in, kind;
    DEFINE INDEX IF NOT EXISTS memory_fact_out ON TABLE memory_fact FIELDS out, kind;
    DEFINE INDEX IF NOT EXISTS memory_fact_tvalid ON TABLE memory_fact FIELDS t_valid;
    DEFINE INDEX IF NOT EXISTS memory_fact_scope ON TABLE memory_fact FIELDS owner_id, scope;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_reflection SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_reflection TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_reflection TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_reflection TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS tree_id ON TABLE memory_reflection TYPE string DEFAULT 'main';
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE memory_reflection TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS depth ON TABLE memory_reflection TYPE int DEFAULT 0
        ASSERT $value >= 0 AND $value <= 8;
    DEFINE FIELD IF NOT EXISTS question ON TABLE memory_reflection TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS statement ON TABLE memory_reflection TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence_ids ON TABLE memory_reflection TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS importance ON TABLE memory_reflection TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_reflection TYPE string DEFAULT 'reflection'
        ASSERT $value IN ['reflection','generalization','insight','goal_seed'];
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_reflection TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_reflection TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_reflection TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_reflection_tree ON TABLE memory_reflection FIELDS owner_id, scope, tree_id, depth;
    DEFINE INDEX IF NOT EXISTS memory_reflection_parent ON TABLE memory_reflection FIELDS parent_id;
    DEFINE INDEX IF NOT EXISTS memory_reflection_fts
        ON TABLE memory_reflection FIELDS statement
        FULLTEXT ANALYZER phoenix_prose BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_community SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_community TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_community TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_community TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS label ON TABLE memory_community TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_community TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS members ON TABLE memory_community TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS cohesion ON TABLE memory_community TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS generation ON TABLE memory_community TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS computed_at ON TABLE memory_community TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_community_scope ON TABLE memory_community FIELDS owner_id, scope, computed_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_profile SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_profile TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_profile TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS subject ON TABLE memory_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_profile TYPE string DEFAULT 'user'
        ASSERT $value IN ['user','agent','bot','project','tool','organization','workspace'];
    DEFINE FIELD IF NOT EXISTS display_name ON TABLE memory_profile TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_profile TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS facts ON TABLE memory_profile TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_profile TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS source_refs ON TABLE memory_profile TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_profile TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_profile TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_profile TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_profile_subject ON TABLE memory_profile FIELDS owner_id, scope, kind, subject UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_profile_fts
        ON TABLE memory_profile FIELDS summary
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_profile_hnsw
        ON TABLE memory_profile FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_affect_state SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_affect_state TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_affect_state TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_affect_state TYPE string DEFAULT 'agent';
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_affect_state TYPE string;
    DEFINE FIELD IF NOT EXISTS valence ON TABLE memory_affect_state TYPE number DEFAULT 0
        ASSERT $value >= -1 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS arousal ON TABLE memory_affect_state TYPE number DEFAULT 0
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS label ON TABLE memory_affect_state TYPE string DEFAULT 'neutral'
        ASSERT $value IN ['neutral','positive','negative','curious','frustrated','confident','cautious'];
    DEFINE FIELD IF NOT EXISTS mood_note ON TABLE memory_affect_state TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_affect_state TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_affect_agent ON TABLE memory_affect_state FIELDS owner_id, agent_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_blackboard SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_blackboard TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_blackboard TYPE string DEFAULT 'swarm';
    DEFINE FIELD IF NOT EXISTS swarm_id ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS topic ON TABLE memory_blackboard TYPE string DEFAULT 'general';
    DEFINE FIELD IF NOT EXISTS key ON TABLE memory_blackboard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS content_kind ON TABLE memory_blackboard TYPE string DEFAULT 'note'
        ASSERT $value IN ['note','claim','answer','artifact','task','signal'];
    DEFINE FIELD IF NOT EXISTS written_by ON TABLE memory_blackboard TYPE string;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE memory_blackboard TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS supersedes ON TABLE memory_blackboard TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS superseded_by ON TABLE memory_blackboard TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_blackboard TYPE string DEFAULT 'active'
        ASSERT $value IN ['active','superseded','expired','withdrawn'];
    DEFINE FIELD IF NOT EXISTS visibility ON TABLE memory_blackboard TYPE string DEFAULT 'swarm'
        ASSERT $value IN ['swarm','member','private'];
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_blackboard TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_blackboard TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_blackboard TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_topic ON TABLE memory_blackboard FIELDS swarm_id, topic;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_state ON TABLE memory_blackboard FIELDS swarm_id, state;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_updated ON TABLE memory_blackboard FIELDS swarm_id, updated_at;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_fts
        ON TABLE memory_blackboard FIELDS content
        FULLTEXT ANALYZER phoenix_prose BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS phoenix_board_message SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_board_message TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE phoenix_board_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE phoenix_board_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS topic ON TABLE phoenix_board_message TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE phoenix_board_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE phoenix_board_message TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 16384;
    DEFINE FIELD IF NOT EXISTS status ON TABLE phoenix_board_message TYPE string
        ASSERT $value IN ['open', 'read'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_board_message TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_record_id ON TABLE phoenix_board_message FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_thread ON TABLE phoenix_board_message FIELDS thread_id;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_task ON TABLE phoenix_board_message FIELDS task_id;
    DEFINE INDEX IF NOT EXISTS phoenix_board_message_created ON TABLE phoenix_board_message FIELDS created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_bandit SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_bandit TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_bandit TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_bandit TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE memory_bandit TYPE string
        ASSERT $value IN ['lexical','vector','hybrid','graph','ppr'];
    DEFINE FIELD IF NOT EXISTS pulls ON TABLE memory_bandit TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS reward_sum ON TABLE memory_bandit TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS reward_sq ON TABLE memory_bandit TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE memory_bandit TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_bandit_strategy ON TABLE memory_bandit FIELDS owner_id, scope, strategy UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_recall_feedback SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_recall_feedback TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS trace_id ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE memory_recall_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS useful ON TABLE memory_recall_feedback TYPE bool;
    DEFINE FIELD IF NOT EXISTS note ON TABLE memory_recall_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_recall_feedback TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_recall_feedback_trace ON TABLE memory_recall_feedback FIELDS trace_id;
    DEFINE INDEX IF NOT EXISTS memory_recall_feedback_scope ON TABLE memory_recall_feedback FIELDS owner_id, scope, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_unknown SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_unknown TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_unknown TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_unknown TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS question ON TABLE memory_unknown TYPE string;
    DEFINE FIELD IF NOT EXISTS why ON TABLE memory_unknown TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE memory_unknown TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_unknown TYPE string DEFAULT 'open'
        ASSERT $value IN ['open','probing','resolved','abandoned'];
    DEFINE FIELD IF NOT EXISTS attempts ON TABLE memory_unknown TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS answer ON TABLE memory_unknown TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE memory_unknown TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_unknown TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_unknown TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_unknown_state ON TABLE memory_unknown FIELDS owner_id, scope, state;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_cue_hit SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_cue_hit TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS prospective_id ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS cue ON TABLE memory_cue_hit TYPE string;
    DEFINE FIELD IF NOT EXISTS cue_kind ON TABLE memory_cue_hit TYPE string DEFAULT 'keyword'
        ASSERT $value IN ['keyword','time','context'];
    DEFINE FIELD IF NOT EXISTS matched_at ON TABLE memory_cue_hit TYPE datetime;
    DEFINE FIELD IF NOT EXISTS fired ON TABLE memory_cue_hit TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS context_snippet ON TABLE memory_cue_hit TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS memory_cue_hit_prospective ON TABLE memory_cue_hit FIELDS prospective_id;
    DEFINE INDEX IF NOT EXISTS memory_cue_hit_scope ON TABLE memory_cue_hit FIELDS owner_id, scope, matched_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_sensory_snapshot SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_sensory_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_sensory_snapshot TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_sensory_snapshot TYPE string DEFAULT 'agent';
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_sensory_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS entries ON TABLE memory_sensory_snapshot TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS dropped ON TABLE memory_sensory_snapshot TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS captured_at ON TABLE memory_sensory_snapshot TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_sensory_agent ON TABLE memory_sensory_snapshot FIELDS owner_id, agent_id, captured_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_working_page SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_working_page TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_working_page TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_working_page TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE memory_working_page TYPE string;
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE memory_working_page TYPE string;
    DEFINE FIELD IF NOT EXISTS page_no ON TABLE memory_working_page TYPE int DEFAULT 0
        ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS entries ON TABLE memory_working_page TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS pinned ON TABLE memory_working_page TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS token_estimate ON TABLE memory_working_page TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_working_page TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_working_page TYPE datetime;
    DEFINE FIELD IF NOT EXISTS spilled_at ON TABLE memory_working_page TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_working_page_task
        ON TABLE memory_working_page FIELDS owner_id, agent_id, task_id, page_no UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_handoff SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_handoff TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_handoff TYPE string DEFAULT 'workspace';
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE memory_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS to_agent ON TABLE memory_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE memory_handoff TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS payload ON TABLE memory_handoff TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS state ON TABLE memory_handoff TYPE string DEFAULT 'open'
        ASSERT $value IN ['open','consumed','expired'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_handoff TYPE datetime;
    DEFINE FIELD IF NOT EXISTS consumed_at ON TABLE memory_handoff TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE memory_handoff TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_handoff_to ON TABLE memory_handoff FIELDS to_agent, state;
    DEFINE INDEX IF NOT EXISTS memory_handoff_scope ON TABLE memory_handoff FIELDS owner_id, scope, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_skill SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_skill TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_skill TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_skill TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS name ON TABLE memory_skill TYPE string;
    DEFINE FIELD IF NOT EXISTS name_normalized ON TABLE memory_skill TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE memory_skill TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS steps ON TABLE memory_skill TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS triggers ON TABLE memory_skill TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS status ON TABLE memory_skill TYPE string DEFAULT 'candidate'
        ASSERT $value IN ['candidate','active','retired'];
    DEFINE FIELD IF NOT EXISTS success_count ON TABLE memory_skill TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS failure_count ON TABLE memory_skill TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS version ON TABLE memory_skill TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS source_refs ON TABLE memory_skill TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_skill TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_skill TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_skill TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_skill_name ON TABLE memory_skill FIELDS owner_id, scope, name_normalized UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_skill_status ON TABLE memory_skill FIELDS owner_id, scope, status;
    DEFINE INDEX IF NOT EXISTS memory_skill_fts
        ON TABLE memory_skill FIELDS name_normalized
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_skill_hnsw
        ON TABLE memory_skill FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_hierarchy SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_hierarchy TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_hierarchy TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_hierarchy TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS level ON TABLE memory_hierarchy TYPE int DEFAULT 1
        ASSERT $value >= 0 AND $value <= 3;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE memory_hierarchy TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE memory_hierarchy TYPE string;
    DEFINE FIELD IF NOT EXISTS covers_from ON TABLE memory_hierarchy TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS covers_to ON TABLE memory_hierarchy TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS source_ids ON TABLE memory_hierarchy TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS token_count ON TABLE memory_hierarchy TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_hierarchy TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_hierarchy TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_level ON TABLE memory_hierarchy FIELDS owner_id, scope, level, created_at;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_parent ON TABLE memory_hierarchy FIELDS parent_id;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_fts
        ON TABLE memory_hierarchy FIELDS content
        FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS memory_hierarchy_hnsw
        ON TABLE memory_hierarchy FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_agent_model SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_agent_model TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_agent_model TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_agent_model TYPE string DEFAULT 'swarm';
    DEFINE FIELD IF NOT EXISTS subject_agent ON TABLE memory_agent_model TYPE string;
    DEFINE FIELD IF NOT EXISTS observer_agent ON TABLE memory_agent_model TYPE string;
    DEFINE FIELD IF NOT EXISTS trust ON TABLE memory_agent_model TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS skill_tags ON TABLE memory_agent_model TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS reliability_events ON TABLE memory_agent_model TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS collaboration_count ON TABLE memory_agent_model TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_interaction_at ON TABLE memory_agent_model TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS notes ON TABLE memory_agent_model TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_agent_model TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_agent_model TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_agent_model_pair
        ON TABLE memory_agent_model FIELDS owner_id, scope, subject_agent, observer_agent UNIQUE;
    DEFINE INDEX IF NOT EXISTS memory_agent_model_trust
        ON TABLE memory_agent_model FIELDS owner_id, scope, trust;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_calibration SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_calibration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_calibration TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_calibration TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_calibration TYPE string DEFAULT 'recall'
        ASSERT $value IN ['recall','claim'];
    DEFINE FIELD IF NOT EXISTS statement ON TABLE memory_calibration TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS predicted_confidence ON TABLE memory_calibration TYPE number DEFAULT 0.5
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE memory_calibration TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS brier ON TABLE memory_calibration TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_calibration TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE memory_calibration TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS memory_calibration_kind ON TABLE memory_calibration FIELDS owner_id, scope, kind, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS memory_fact_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE memory_fact_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE memory_fact_event TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE memory_fact_event TYPE string DEFAULT 'global';
    DEFINE FIELD IF NOT EXISTS fact_id ON TABLE memory_fact_event TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE memory_fact_event TYPE string DEFAULT 'invalidated';
    DEFINE FIELD IF NOT EXISTS detail ON TABLE memory_fact_event TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE memory_fact_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS memory_fact_event_fact ON TABLE memory_fact_event FIELDS fact_id;
    DEFINE INDEX IF NOT EXISTS memory_fact_event_scope ON TABLE memory_fact_event FIELDS owner_id, scope, created_at;
    
-- @phoenix-statement

    DEFINE EVENT IF NOT EXISTS memory_fact_invalidate ON TABLE memory_fact
        WHEN $event = 'UPDATE' AND $before.t_invalid IS NONE AND $after.t_invalid IS NOT NONE
        THEN (
            CREATE memory_fact_event SET
                record_id = rand::string(18),
                owner_id = $after.owner_id,
                scope = $after.scope,
                fact_id = $after.fact_id,
                kind = 'invalidated',
                detail = { fact_text: $after.fact_text, invalidated_by: $after.invalidated_by },
                created_at = time::now()
        );
    