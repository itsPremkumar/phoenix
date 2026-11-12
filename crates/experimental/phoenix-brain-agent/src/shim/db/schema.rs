//! The `brain_*` schema, applied on every store open.
//!
//! Every statement is idempotent (`IF NOT EXISTS`), so re-opening an
//! existing datastore is cheap and never destroys data.
//!
//! Wave 1 defines the tables the ported code touches plus the tables the
//! Wave-2 memory-engine port will write:
//!
//! | Table | Replaces (SQLite) | Writers |
//! |---|---|---|
//! | `brain_goal_state` | `goal_state` | goal manager (Wave 1, ported) |
//! | `brain_session_flag`-style session columns | `sessions` columns | session service direct SQL (Wave 1, ported; full session rows in Wave 2) |
//! | `brain_document` | `documents` | memory engine index path (Wave 2) |
//! | `brain_chunk_vector` | `content_vectors` + `vectors_vec` | memory engine embedder (Wave 2) |
//!
//! `brain_chunk_vector` is deliberately denormalized (it carries the
//! document's `collection`/`path`/`title`/`active` next to the chunk), which
//! turns the old three-table join into one scan — the same shape the old
//! vector search computed in SQL. There is no vector index on purpose: the
//! embedder dimension is configurable, and the search is a bounded linear
//! scan with cosine computed in Rust, exactly as before. When the embedder
//! dimension is pinned, Wave 2 adds an HNSW index and switches the scan to
//! a served KNN query.

/// Schema statements for one datastore.
pub const SCHEMA: &str = r#"
DEFINE TABLE IF NOT EXISTS brain_goal_state SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_goal_state TYPE string;
DEFINE FIELD IF NOT EXISTS goal_text ON TABLE brain_goal_state TYPE string;
DEFINE FIELD IF NOT EXISTS state ON TABLE brain_goal_state TYPE string;
DEFINE FIELD IF NOT EXISTS turns_used ON TABLE brain_goal_state TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS max_turns ON TABLE brain_goal_state TYPE int;
DEFINE FIELD IF NOT EXISTS consecutive_parse_failures ON TABLE brain_goal_state TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS judge_verdict ON TABLE brain_goal_state TYPE option<string>;
DEFINE FIELD IF NOT EXISTS judge_reason ON TABLE brain_goal_state TYPE option<string>;
DEFINE FIELD IF NOT EXISTS channel ON TABLE brain_goal_state TYPE option<string>;
DEFINE FIELD IF NOT EXISTS channel_chat_id ON TABLE brain_goal_state TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_goal_state TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_goal_state TYPE string;
DEFINE INDEX IF NOT EXISTS brain_goal_state_session
    ON TABLE brain_goal_state FIELDS session_id UNIQUE;

DEFINE TABLE IF NOT EXISTS brain_session SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_session TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE brain_session TYPE option<string>;
DEFINE FIELD IF NOT EXISTS model ON TABLE brain_session TYPE option<string>;
DEFINE FIELD IF NOT EXISTS provider_name ON TABLE brain_session TYPE option<string>;
DEFINE FIELD IF NOT EXISTS token_count ON TABLE brain_session TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS total_cost ON TABLE brain_session TYPE float DEFAULT 0;
DEFINE FIELD IF NOT EXISTS archived_at ON TABLE brain_session TYPE option<string>;
DEFINE FIELD IF NOT EXISTS working_directory ON TABLE brain_session TYPE option<string>;
DEFINE FIELD IF NOT EXISTS auto_title_attempted ON TABLE brain_session TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS project_id ON TABLE brain_session TYPE option<string>;
DEFINE FIELD IF NOT EXISTS channel_chat_key ON TABLE brain_session TYPE option<string>;
DEFINE FIELD IF NOT EXISTS is_subagent ON TABLE brain_session TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_session TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_session TYPE string;
DEFINE INDEX IF NOT EXISTS brain_session_channel_key
    ON TABLE brain_session FIELDS channel_chat_key;

DEFINE TABLE IF NOT EXISTS brain_project SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_project TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE brain_project TYPE string;
DEFINE FIELD IF NOT EXISTS description ON TABLE brain_project TYPE option<string>;
DEFINE FIELD IF NOT EXISTS repo_remote ON TABLE brain_project TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_project TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_project TYPE string;
DEFINE INDEX IF NOT EXISTS brain_project_name ON TABLE brain_project FIELDS name UNIQUE;

DEFINE TABLE IF NOT EXISTS brain_file SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_file TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_file TYPE string;
DEFINE FIELD IF NOT EXISTS path ON TABLE brain_file TYPE string;
DEFINE FIELD IF NOT EXISTS content ON TABLE brain_file TYPE string;
DEFINE FIELD IF NOT EXISTS size ON TABLE brain_file TYPE int;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_file TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_file TYPE string;
DEFINE INDEX IF NOT EXISTS brain_file_session ON TABLE brain_file FIELDS session_id;

DEFINE TABLE IF NOT EXISTS brain_message SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_message TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_message TYPE string;
DEFINE FIELD IF NOT EXISTS role ON TABLE brain_message TYPE string;
DEFINE FIELD IF NOT EXISTS content ON TABLE brain_message TYPE string;
DEFINE FIELD IF NOT EXISTS sequence ON TABLE brain_message TYPE int;
DEFINE FIELD IF NOT EXISTS token_count ON TABLE brain_message TYPE option<int>;
DEFINE FIELD IF NOT EXISTS cost ON TABLE brain_message TYPE option<float>;
DEFINE FIELD IF NOT EXISTS input_tokens ON TABLE brain_message TYPE option<int>;
DEFINE FIELD IF NOT EXISTS cache_creation_tokens ON TABLE brain_message TYPE option<int>;
DEFINE FIELD IF NOT EXISTS cache_read_tokens ON TABLE brain_message TYPE option<int>;
DEFINE FIELD IF NOT EXISTS thinking ON TABLE brain_message TYPE option<string>;
DEFINE FIELD IF NOT EXISTS duration_secs ON TABLE brain_message TYPE option<float>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_message TYPE string;
DEFINE INDEX IF NOT EXISTS brain_message_session ON TABLE brain_message FIELDS session_id, sequence;

DEFINE TABLE IF NOT EXISTS brain_analytics_event SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_analytics_event TYPE string;
DEFINE FIELD IF NOT EXISTS event ON TABLE brain_analytics_event TYPE string;
DEFINE FIELD IF NOT EXISTS provider ON TABLE brain_analytics_event TYPE option<string>;
DEFINE FIELD IF NOT EXISTS model ON TABLE brain_analytics_event TYPE option<string>;
DEFINE FIELD IF NOT EXISTS value ON TABLE brain_analytics_event TYPE float;
DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE brain_analytics_event TYPE string;

DEFINE TABLE IF NOT EXISTS brain_feedback_ledger SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_feedback_ledger TYPE string;
DEFINE FIELD IF NOT EXISTS event ON TABLE brain_feedback_ledger TYPE string;
DEFINE FIELD IF NOT EXISTS dimension ON TABLE brain_feedback_ledger TYPE string;
DEFINE FIELD IF NOT EXISTS value ON TABLE brain_feedback_ledger TYPE float;
DEFINE FIELD IF NOT EXISTS meta ON TABLE brain_feedback_ledger TYPE option<string>;
DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE brain_feedback_ledger TYPE string;
DEFINE INDEX IF NOT EXISTS brain_feedback_ledger_dim ON TABLE brain_feedback_ledger FIELDS dimension;

DEFINE TABLE IF NOT EXISTS brain_tool_execution SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_tool_execution TYPE string;
DEFINE FIELD IF NOT EXISTS message_id ON TABLE brain_tool_execution TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_tool_execution TYPE string;
DEFINE FIELD IF NOT EXISTS tool_name ON TABLE brain_tool_execution TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE brain_tool_execution TYPE string;
DEFINE FIELD IF NOT EXISTS provider ON TABLE brain_tool_execution TYPE option<string>;
DEFINE FIELD IF NOT EXISTS model ON TABLE brain_tool_execution TYPE option<string>;
DEFINE FIELD IF NOT EXISTS detail ON TABLE brain_tool_execution TYPE option<string>;
DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE brain_tool_execution TYPE string;
DEFINE INDEX IF NOT EXISTS brain_tool_execution_session ON TABLE brain_tool_execution FIELDS session_id;

DEFINE TABLE IF NOT EXISTS brain_turn_retrieval SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_turn_retrieval TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_turn_retrieval TYPE string;
DEFINE FIELD IF NOT EXISTS message_id ON TABLE brain_turn_retrieval TYPE string;
DEFINE FIELD IF NOT EXISTS tool_name ON TABLE brain_turn_retrieval TYPE string;
DEFINE FIELD IF NOT EXISTS kind ON TABLE brain_turn_retrieval TYPE string;
DEFINE FIELD IF NOT EXISTS target ON TABLE brain_turn_retrieval TYPE string;
DEFINE FIELD IF NOT EXISTS hash ON TABLE brain_turn_retrieval TYPE option<string>;
DEFINE FIELD IF NOT EXISTS preview ON TABLE brain_turn_retrieval TYPE option<string>;
DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE brain_turn_retrieval TYPE string;

DEFINE TABLE IF NOT EXISTS brain_recent_path SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS working_directory ON TABLE brain_recent_path TYPE string;
DEFINE FIELD IF NOT EXISTS path ON TABLE brain_recent_path TYPE string;
DEFINE FIELD IF NOT EXISTS hits ON TABLE brain_recent_path TYPE int DEFAULT 1;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_recent_path TYPE string;
DEFINE INDEX IF NOT EXISTS brain_recent_path_dir ON TABLE brain_recent_path FIELDS working_directory, path UNIQUE;

DEFINE TABLE IF NOT EXISTS brain_session_skill SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_session_skill TYPE string;
DEFINE FIELD IF NOT EXISTS slug ON TABLE brain_session_skill TYPE string;
DEFINE FIELD IF NOT EXISTS epoch ON TABLE brain_session_skill TYPE int;
DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE brain_session_skill TYPE string;

DEFINE TABLE IF NOT EXISTS brain_plan_card SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_plan_card TYPE string;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE brain_plan_card TYPE option<int>;
DEFINE FIELD IF NOT EXISTS signature ON TABLE brain_plan_card TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_plan_card TYPE string;

DEFINE TABLE IF NOT EXISTS brain_decision_cache SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS filter ON TABLE brain_decision_cache TYPE string;
DEFINE FIELD IF NOT EXISTS tier ON TABLE brain_decision_cache TYPE string;
DEFINE FIELD IF NOT EXISTS result_json ON TABLE brain_decision_cache TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_decision_cache TYPE string;
DEFINE INDEX IF NOT EXISTS brain_decision_cache_filter ON TABLE brain_decision_cache FIELDS filter;

DEFINE TABLE IF NOT EXISTS brain_decision_stats SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS tier ON TABLE brain_decision_stats TYPE string;
DEFINE FIELD IF NOT EXISTS hits ON TABLE brain_decision_stats TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS misses ON TABLE brain_decision_stats TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS skips ON TABLE brain_decision_stats TYPE int DEFAULT 0;
DEFINE INDEX IF NOT EXISTS brain_decision_stats_tier ON TABLE brain_decision_stats FIELDS tier UNIQUE;

DEFINE TABLE IF NOT EXISTS brain_background_task SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_background_task TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_background_task TYPE string;
DEFINE FIELD IF NOT EXISTS label ON TABLE brain_background_task TYPE string;
DEFINE FIELD IF NOT EXISTS command ON TABLE brain_background_task TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_background_task TYPE string;

DEFINE TABLE IF NOT EXISTS brain_notify_queue SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_notify_queue TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_notify_queue TYPE string;
DEFINE FIELD IF NOT EXISTS context_text ON TABLE brain_notify_queue TYPE string;
DEFINE FIELD IF NOT EXISTS display_text ON TABLE brain_notify_queue TYPE string;
DEFINE FIELD IF NOT EXISTS origin ON TABLE brain_notify_queue TYPE string;
DEFINE FIELD IF NOT EXISTS bg_meta ON TABLE brain_notify_queue TYPE option<string>;
DEFINE FIELD IF NOT EXISTS claimed_at ON TABLE brain_notify_queue TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_notify_queue TYPE string;

DEFINE TABLE IF NOT EXISTS brain_pending_request SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_pending_request TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_pending_request TYPE string;
DEFINE FIELD IF NOT EXISTS message ON TABLE brain_pending_request TYPE string;
DEFINE FIELD IF NOT EXISTS channel ON TABLE brain_pending_request TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_pending_request TYPE string;

DEFINE TABLE IF NOT EXISTS brain_session_binding SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS key ON TABLE brain_session_binding TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_session_binding TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_session_binding TYPE string;
DEFINE INDEX IF NOT EXISTS brain_session_binding_key ON TABLE brain_session_binding FIELDS key UNIQUE;

DEFINE TABLE IF NOT EXISTS brain_channel_message SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS channel ON TABLE brain_channel_message TYPE string;
DEFINE FIELD IF NOT EXISTS chat_id ON TABLE brain_channel_message TYPE string;
DEFINE FIELD IF NOT EXISTS role ON TABLE brain_channel_message TYPE string;
DEFINE FIELD IF NOT EXISTS content ON TABLE brain_channel_message TYPE string;
DEFINE FIELD IF NOT EXISTS topic_id ON TABLE brain_channel_message TYPE option<int>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_channel_message TYPE string;
DEFINE INDEX IF NOT EXISTS brain_channel_message_chat ON TABLE brain_channel_message FIELDS channel, chat_id, created_at;

DEFINE TABLE IF NOT EXISTS brain_cron_job SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE brain_cron_job TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE brain_cron_job TYPE string;
DEFINE FIELD IF NOT EXISTS enabled ON TABLE brain_cron_job TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS prompt ON TABLE brain_cron_job TYPE string;
DEFINE FIELD IF NOT EXISTS cron_expr ON TABLE brain_cron_job TYPE string;
DEFINE FIELD IF NOT EXISTS timezone ON TABLE brain_cron_job TYPE string DEFAULT 'UTC';
DEFINE FIELD IF NOT EXISTS deliver_to ON TABLE brain_cron_job TYPE option<string>;
DEFINE FIELD IF NOT EXISTS deliver_api_key ON TABLE brain_cron_job TYPE option<string>;
DEFINE FIELD IF NOT EXISTS provider ON TABLE brain_cron_job TYPE option<string>;
DEFINE FIELD IF NOT EXISTS model ON TABLE brain_cron_job TYPE option<string>;
DEFINE FIELD IF NOT EXISTS profile_name ON TABLE brain_cron_job TYPE string DEFAULT 'default';
DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE brain_cron_job TYPE option<string>;
DEFINE FIELD IF NOT EXISTS next_run_at ON TABLE brain_cron_job TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_cron_job TYPE string;
DEFINE INDEX IF NOT EXISTS brain_cron_job_name ON TABLE brain_cron_job FIELDS name UNIQUE;

DEFINE TABLE IF NOT EXISTS brain_cron_job_run SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS job_id ON TABLE brain_cron_job_run TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE brain_cron_job_run TYPE string;
DEFINE FIELD IF NOT EXISTS detail ON TABLE brain_cron_job_run TYPE option<string>;
DEFINE FIELD IF NOT EXISTS ran_at ON TABLE brain_cron_job_run TYPE string;
DEFINE INDEX IF NOT EXISTS brain_cron_job_run_job ON TABLE brain_cron_job_run FIELDS job_id, ran_at;

DEFINE TABLE IF NOT EXISTS brain_telegram_chat_topics SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS chat_id ON TABLE brain_telegram_chat_topics TYPE string;
DEFINE FIELD IF NOT EXISTS topic_id ON TABLE brain_telegram_chat_topics TYPE int;
DEFINE FIELD IF NOT EXISTS name ON TABLE brain_telegram_chat_topics TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_telegram_chat_topics TYPE string;
DEFINE INDEX IF NOT EXISTS brain_telegram_chat_topics_chat
    ON TABLE brain_telegram_chat_topics FIELDS chat_id;

DEFINE TABLE IF NOT EXISTS brain_usage_ledger SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE brain_usage_ledger TYPE string;
DEFINE FIELD IF NOT EXISTS provider ON TABLE brain_usage_ledger TYPE string;
DEFINE FIELD IF NOT EXISTS model ON TABLE brain_usage_ledger TYPE string;
DEFINE FIELD IF NOT EXISTS token_count ON TABLE brain_usage_ledger TYPE int;
DEFINE FIELD IF NOT EXISTS cost ON TABLE brain_usage_ledger TYPE float;
DEFINE FIELD IF NOT EXISTS cache_read_tokens ON TABLE brain_usage_ledger TYPE option<int>;
DEFINE FIELD IF NOT EXISTS prompt_tokens ON TABLE brain_usage_ledger TYPE int;
DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE brain_usage_ledger TYPE string;
DEFINE INDEX IF NOT EXISTS brain_usage_ledger_session ON TABLE brain_usage_ledger FIELDS session_id;

DEFINE TABLE IF NOT EXISTS brain_content SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS doc ON TABLE brain_content TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_content TYPE string;

-- Full-text search over document bodies: the port of the SQLite FTS5
-- documents_fts table. BM25 scoring through the engine's search index.
DEFINE ANALYZER IF NOT EXISTS brain_doc_text TOKENIZERS blank,class FILTERS lowercase,snowball(english);
DEFINE INDEX IF NOT EXISTS brain_document_fts ON TABLE brain_document FIELDS body SEARCH ANALYZER brain_doc_text BM25;

DEFINE TABLE IF NOT EXISTS brain_symbol SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS symbol_name ON TABLE brain_symbol TYPE string;
DEFINE FIELD IF NOT EXISTS kind ON TABLE brain_symbol TYPE string;
DEFINE FIELD IF NOT EXISTS file_path ON TABLE brain_symbol TYPE string;
DEFINE FIELD IF NOT EXISTS start_line ON TABLE brain_symbol TYPE int;
DEFINE FIELD IF NOT EXISTS end_line ON TABLE brain_symbol TYPE int;
DEFINE FIELD IF NOT EXISTS indexed_at ON TABLE brain_symbol TYPE string;
DEFINE INDEX IF NOT EXISTS brain_symbol_name ON TABLE brain_symbol FIELDS symbol_name;

DEFINE TABLE IF NOT EXISTS brain_call_edge SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS caller_symbol ON TABLE brain_call_edge TYPE string;
DEFINE FIELD IF NOT EXISTS callee_symbol ON TABLE brain_call_edge TYPE string;
DEFINE FIELD IF NOT EXISTS file_path ON TABLE brain_call_edge TYPE string;
DEFINE FIELD IF NOT EXISTS call_line ON TABLE brain_call_edge TYPE int;
DEFINE FIELD IF NOT EXISTS indexed_at ON TABLE brain_call_edge TYPE string;
DEFINE INDEX IF NOT EXISTS brain_call_edge_caller ON TABLE brain_call_edge FIELDS caller_symbol;
DEFINE INDEX IF NOT EXISTS brain_call_edge_callee ON TABLE brain_call_edge FIELDS callee_symbol;

DEFINE TABLE IF NOT EXISTS brain_import SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS module_path ON TABLE brain_import TYPE string;
DEFINE FIELD IF NOT EXISTS file_path ON TABLE brain_import TYPE string;
DEFINE FIELD IF NOT EXISTS import_line ON TABLE brain_import TYPE int;
DEFINE FIELD IF NOT EXISTS indexed_at ON TABLE brain_import TYPE string;

DEFINE TABLE IF NOT EXISTS brain_document SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS collection ON TABLE brain_document TYPE string;
DEFINE FIELD IF NOT EXISTS path ON TABLE brain_document TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE brain_document TYPE string;
DEFINE FIELD IF NOT EXISTS hash ON TABLE brain_document TYPE string;
DEFINE FIELD IF NOT EXISTS body ON TABLE brain_document TYPE option<string>;
DEFINE FIELD IF NOT EXISTS active ON TABLE brain_document TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE brain_document TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_document TYPE string;
DEFINE INDEX IF NOT EXISTS brain_document_collection ON TABLE brain_document FIELDS collection, active;
DEFINE INDEX IF NOT EXISTS brain_document_hash ON TABLE brain_document FIELDS hash;
DEFINE INDEX IF NOT EXISTS brain_document_path ON TABLE brain_document FIELDS path, active;

DEFINE TABLE IF NOT EXISTS brain_chunk_vector SCHEMAFULL PERMISSIONS FULL;
DEFINE FIELD IF NOT EXISTS collection ON TABLE brain_chunk_vector TYPE string;
DEFINE FIELD IF NOT EXISTS path ON TABLE brain_chunk_vector TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE brain_chunk_vector TYPE string;
DEFINE FIELD IF NOT EXISTS hash ON TABLE brain_chunk_vector TYPE string;
DEFINE FIELD IF NOT EXISTS seq ON TABLE brain_chunk_vector TYPE int;
DEFINE FIELD IF NOT EXISTS pos ON TABLE brain_chunk_vector TYPE int;
DEFINE FIELD IF NOT EXISTS model ON TABLE brain_chunk_vector TYPE string;
DEFINE FIELD IF NOT EXISTS embedding ON TABLE brain_chunk_vector TYPE array<float>;
DEFINE FIELD IF NOT EXISTS chunk_hash ON TABLE brain_chunk_vector TYPE option<string>;
DEFINE FIELD IF NOT EXISTS active ON TABLE brain_chunk_vector TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE brain_chunk_vector TYPE string;
DEFINE INDEX IF NOT EXISTS brain_chunk_vector_doc ON TABLE brain_chunk_vector FIELDS collection, path;
DEFINE INDEX IF NOT EXISTS brain_chunk_vector_model ON TABLE brain_chunk_vector FIELDS model;
"#;
