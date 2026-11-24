//! Schema constants and the legacy `all_statements()` entry point.
//!
//! The DDL now lives exclusively in `config/migrations/*.surql`, embedded at
//! compile time by [`migrations::migration_statements`]. `all_statements()`
//! delegates to it so existing consumers see the same byte-for-byte statement
//! sequence. Only non-DDL constants and pure helper functions remain here.

#[path = "../migrations.rs"]
pub mod migrations;

pub const EMBEDDING_DIMENSION: usize = 384;

pub const SCHEMA_REVISION: u32 = 1;

pub const MEMORY_TABLE: &str = "memory_item";
pub const MEMORY_VECTOR_TABLE: &str = "memory_vector";
pub const MEMORY_RELATION_TABLE: &str = "memory_rel";
pub const MEMORY_TRACE_TABLE: &str = "memory_recall_trace";
pub const MEMORY_PROPOSAL_TABLE: &str = "memory_proposal";
pub const MEMORY_CONFLICT_TABLE: &str = "memory_conflict";
pub const MEMORY_RECALLED_EDGE_TABLE: &str = "recalled";
pub const MEMORY_UNCERTAIN_EDGE_TABLE: &str = "uncertain_about";
pub const MEMORY_LINKED_EDGE_TABLE: &str = "linked_to";
pub const MEMORY_CORROBORATION_EDGE_TABLE: &str = "corroborated_by";
pub const SESSION_TABLE: &str = "session";
pub const MEMORY_CONSOLIDATION_TABLE: &str = "memory_consolidation";
pub const META_TABLE: &str = "phoenix_meta";
pub const SESSION_PEER_TABLE: &str = "session_peer";
pub const SESSION_MESSAGE_TABLE: &str = "session_message";
pub const PROJECT_TABLE: &str = "phoenix_project";
pub const PEER_IDENTITY_TABLE: &str = "phoenix_peer_identity";
pub const PEER_INVITE_TABLE: &str = "phoenix_peer_invite";
pub const PEER_PAIRING_TABLE: &str = "phoenix_peer_pairing";
pub const PEER_RECEIPT_TABLE: &str = "phoenix_peer_receipt";
pub const LEARNING_FEEDBACK_TABLE: &str = "learning_feedback";
pub const LEARNING_DECISION_TABLE: &str = "learning_decision";
pub const LEARNING_BELIEF_TABLE: &str = "learning_belief";

pub const MEMORY_ENTITY_TABLE: &str = "memory_entity";
pub const MEMORY_FACT_TABLE: &str = "memory_fact";
pub const MEMORY_REFLECTION_TABLE: &str = "memory_reflection";
pub const MEMORY_COMMUNITY_TABLE: &str = "memory_community";
pub const MEMORY_PROFILE_TABLE: &str = "memory_profile";
pub const MEMORY_AFFECT_TABLE: &str = "memory_affect_state";
pub const MEMORY_BLACKBOARD_TABLE: &str = "memory_blackboard";
pub const MEMORY_BANDIT_TABLE: &str = "memory_bandit";
pub const MEMORY_FEEDBACK_TABLE: &str = "memory_recall_feedback";
pub const MEMORY_UNKNOWN_TABLE: &str = "memory_unknown";
pub const MEMORY_CUE_HIT_TABLE: &str = "memory_cue_hit";
pub const MEMORY_SENSORY_TABLE: &str = "memory_sensory_snapshot";
pub const MEMORY_WORKING_PAGE_TABLE: &str = "memory_working_page";
pub const MEMORY_HANDOFF_TABLE: &str = "memory_handoff";
pub const MEMORY_SKILL_TABLE: &str = "memory_skill";
pub const MEMORY_HIERARCHY_TABLE: &str = "memory_hierarchy";
pub const MEMORY_AGENT_MODEL_TABLE: &str = "memory_agent_model";
pub const MEMORY_CALIBRATION_TABLE: &str = "memory_calibration";
pub const MEMORY_FACT_EVENT_TABLE: &str = "memory_fact_event";
pub const MEMORY_PARAMETRIC_REGISTRY_TABLE: &str = "memory_parametric_registry";

pub const GRAPH_DOCUMENT_TABLE: &str = "graph_document";
pub const GRAPH_CHUNK_TABLE: &str = "graph_chunk";
pub const GRAPH_CHUNK_VECTOR_TABLE: &str = "graph_chunk_vec";
pub const GRAPH_ENTITY_TABLE: &str = "graph_entity";
pub const GRAPH_ENTITY_VECTOR_TABLE: &str = "graph_entity_vec";
pub const GRAPH_RELATION_TABLE: &str = "graph_rel";
pub const GRAPH_RELATION_VECTOR_TABLE: &str = "graph_rel_vec";
pub const GRAPH_CLAIM_TABLE: &str = "graph_claim";
pub const GRAPH_MENTION_TABLE: &str = "graph_mentions";
pub const GRAPH_COMMUNITY_TABLE: &str = "graph_community";
pub const GRAPH_MEMBER_TABLE: &str = "graph_member";
pub const GRAPH_TRACE_TABLE: &str = "graph_query_trace";

pub const ANALYZER: &str = "phoenix_prose";

/// Kept as a `&[&str]` constant because `phoenix-storage-contracts` consumes it
/// directly; its value is the `0003_substrate` migration's statement groups.
pub const SUBSTRATE_SCHEMA: &[&str] = &[
    r#"
    DEFINE FIELD IF NOT EXISTS trigger_when ON TABLE memory_item TYPE option<object> FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE memory_item TYPE option<array>;
    DEFINE FIELD IF NOT EXISTS level ON TABLE memory_item TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS covers ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS embedding ON TABLE memory_item TYPE option<array<float>>;
    // Temporal-KG facts (plan W3.2): the predicate/object pair rides on the
    // canonical record, so a bi-temporal fact needs no parallel table.
    DEFINE FIELD IF NOT EXISTS predicate ON TABLE memory_item TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS object ON TABLE memory_item TYPE option<string>;
    // The typed spatial payload (roadmap §4.4): point / region / path with
    // frame, units and uncertainty. FLEXIBLE so callers can extend the shape;
    // validation lives in Rust (`crate::memory_substrate`).
    DEFINE FIELD IF NOT EXISTS spatial ON TABLE memory_item TYPE option<object> FLEXIBLE;
    DEFINE INDEX IF NOT EXISTS memory_item_fact
        ON TABLE memory_item FIELDS owner_id, about, predicate, state;
    DEFINE INDEX IF NOT EXISTS memory_item_intentions
        ON TABLE memory_item FIELDS owner_id, category, state;
    "#,
    r#"
    DEFINE INDEX IF NOT EXISTS memory_item_hnsw
        ON TABLE memory_item
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS linked_to TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE linked_to TYPE string DEFAULT 'elaborates'
        ASSERT $value IN ['elaborates','contradicts','supports','derives_from'];
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE linked_to TYPE number DEFAULT 0.7
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS at ON TABLE linked_to TYPE datetime;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE linked_to TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE linked_to TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS linked_to_out ON TABLE linked_to FIELDS out, kind;
    DEFINE INDEX IF NOT EXISTS linked_to_in ON TABLE linked_to FIELDS in, kind;
    "#,
    r#"
    DEFINE TABLE IF NOT EXISTS corroborated_by TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS by_agent ON TABLE corroborated_by TYPE string;
    DEFINE FIELD IF NOT EXISTS at ON TABLE corroborated_by TYPE datetime;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE corroborated_by TYPE string DEFAULT '__legacy__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE corroborated_by TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS corroborated_by_target ON TABLE corroborated_by FIELDS out, by_agent;
    DEFINE INDEX IF NOT EXISTS corroborated_by_source ON TABLE corroborated_by FIELDS in;
    "#,
    r#"
    DEFINE FIELD IF NOT EXISTS payload ON TABLE memory_blackboard TYPE option<object> FLEXIBLE;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_section
        ON TABLE memory_blackboard FIELDS owner_id, swarm_id, topic, key, state;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_section_state
        ON TABLE memory_blackboard FIELDS owner_id, swarm_id, topic, state, updated_at;
    "#,
];

pub fn all_statements() -> Vec<&'static str> {
    crate::migrations::migration_statements()
}

pub fn owner_scoped_tables() -> Vec<String> {
    let mut tables: Vec<String> = Vec::new();
    for (table, _) in owner_scoped_keys() {
        if !tables.iter().any(|existing| existing == &table) {
            tables.push(table);
        }
    }
    tables
}

pub fn owner_scoped_keys() -> Vec<(String, Vec<String>)> {
    let unique = owner_unique_index_columns();
    let mut keys: Vec<(String, Vec<String>)> = Vec::new();
    for table in owner_scoped_fields() {
        let columns = unique.get(&table).cloned().unwrap_or_default();
        if !keys.iter().any(|(existing, _)| existing == &table) {
            keys.push((table, columns));
        }
    }
    keys
}

fn owner_scoped_fields() -> Vec<String> {
    let mut tables: Vec<String> = Vec::new();
    for statement in all_statements() {
        for clause in statement.split(';') {
            let clause = clause.trim();
            let Some(rest) = clause.strip_prefix("DEFINE FIELD") else {
                continue;
            };
            let rest = rest.trim_start();
            let rest = rest
                .strip_prefix("IF NOT EXISTS")
                .or_else(|| rest.strip_prefix("OVERWRITE"))
                .unwrap_or(rest)
                .trim_start();
            if rest.split_whitespace().next() != Some("owner_id") {
                continue;
            }
            let Some((_, after)) = rest.split_once(" ON TABLE ") else {
                continue;
            };
            let table = after.trim_start().split_whitespace().next().unwrap_or_default();
            if !table.is_empty() && !tables.iter().any(|existing| existing == table) {
                tables.push(table.to_string());
            }
        }
    }
    tables
}

fn owner_unique_index_columns() -> std::collections::BTreeMap<String, Vec<String>> {
    let mut columns = std::collections::BTreeMap::new();
    for statement in all_statements() {
        for clause in statement.split(';') {
            let clause = clause.trim();
            let Some(rest) = clause.strip_prefix("DEFINE INDEX") else {
                continue;
            };
            let rest = rest.trim_start();
            let rest = rest
                .strip_prefix("IF NOT EXISTS")
                .or_else(|| rest.strip_prefix("OVERWRITE"))
                .unwrap_or(rest)
                .trim_start();
            let Some((_, after)) = rest.split_once(" ON TABLE ") else {
                continue;
            };
            let mut parts = after.split_whitespace();
            let Some(table) = parts.next() else {
                continue;
            };
            if !matches!(parts.next(), Some("FIELDS") | Some("COLUMNS")) {
                continue;
            }
            let listed = parts
                .filter(|part| *part != "UNIQUE")
                .collect::<Vec<_>>()
                .join(" ");
            let listed = listed
                .split(',')
                .map(|column| column.trim().to_string())
                .filter(|column| !column.is_empty())
                .collect::<Vec<_>>();
            if listed.iter().any(|column| column == "owner_id") {
                columns
                    .entry(table.to_string())
                    .or_insert(listed);
            }
        }
    }
    columns
}
