-- Phoenix schema migration: 0003_substrate.surql (source: SUBSTRATE_SCHEMA)
-- @phoenix-statement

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
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS memory_item_hnsw
        ON TABLE memory_item
        FIELDS embedding
        HNSW DIMENSION 384 DIST COSINE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS linked_to TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE linked_to TYPE string DEFAULT 'elaborates'
        ASSERT $value IN ['elaborates','contradicts','supports','derives_from'];
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE linked_to TYPE number DEFAULT 0.7
        ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS at ON TABLE linked_to TYPE datetime;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE linked_to TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE linked_to TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS linked_to_out ON TABLE linked_to FIELDS out, kind;
    DEFINE INDEX IF NOT EXISTS linked_to_in ON TABLE linked_to FIELDS in, kind;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS corroborated_by TYPE RELATION IN memory_item OUT memory_item;
    DEFINE FIELD IF NOT EXISTS by_agent ON TABLE corroborated_by TYPE string;
    DEFINE FIELD IF NOT EXISTS at ON TABLE corroborated_by TYPE datetime;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE corroborated_by TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS scope ON TABLE corroborated_by TYPE string DEFAULT 'global';
    DEFINE INDEX IF NOT EXISTS corroborated_by_target ON TABLE corroborated_by FIELDS out, by_agent;
    DEFINE INDEX IF NOT EXISTS corroborated_by_source ON TABLE corroborated_by FIELDS in;
    
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS payload ON TABLE memory_blackboard TYPE option<object> FLEXIBLE;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_section
        ON TABLE memory_blackboard FIELDS owner_id, swarm_id, topic, key, state;
    DEFINE INDEX IF NOT EXISTS memory_blackboard_section_state
        ON TABLE memory_blackboard FIELDS owner_id, swarm_id, topic, state, updated_at;
    