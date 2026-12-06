-- Phoenix schema migration: 0021_unification.surql (source: UNIFICATION_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS skill_doc SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id       ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS slug           ON TABLE skill_doc TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS name           ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS description    ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS body_md        ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS tier           ON TABLE skill_doc TYPE string ASSERT $value IN ['bundled', 'curated', 'custom', 'proposed'];
    DEFINE FIELD IF NOT EXISTS active_version ON TABLE skill_doc TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS source_hash    ON TABLE skill_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS embedding      ON TABLE skill_doc TYPE option<array<float>>;
    DEFINE FIELD IF NOT EXISTS updated_at     ON TABLE skill_doc TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS skill_doc_unique_idx ON TABLE skill_doc FIELDS owner_id, slug UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_doc_name_bm25  ON TABLE skill_doc FIELDS name FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS skill_doc_desc_bm25  ON TABLE skill_doc FIELDS description FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS skill_doc_body_bm25  ON TABLE skill_doc FIELDS body_md FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS skill_doc_vec_idx    ON TABLE skill_doc FIELDS embedding DISKANN DIMENSION 384 DIST COSINE TYPE F16;

    DEFINE TABLE IF NOT EXISTS uses_skill TYPE RELATION IN phoenix_project|bot OUT skill_doc SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE uses_skill TYPE datetime DEFAULT time::now();

    DEFINE TABLE IF NOT EXISTS soul_doc SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE soul_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS kind       ON TABLE soul_doc TYPE string ASSERT $value IN ['soul', 'user'];
    DEFINE FIELD IF NOT EXISTS scope_id   ON TABLE soul_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS body_md    ON TABLE soul_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS version    ON TABLE soul_doc TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE soul_doc TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS soul_doc_unique_idx ON TABLE soul_doc FIELDS owner_id, kind, scope_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS prompt_history SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE prompt_history TYPE string;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE prompt_history TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS text       ON TABLE prompt_history TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE prompt_history TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS prompt_history_bm25_idx ON TABLE prompt_history FIELDS text FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS prompt_history_time_idx ON TABLE prompt_history FIELDS owner_id, created_at;

    DEFINE TABLE IF NOT EXISTS operator_pref SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE operator_pref TYPE string;
    DEFINE FIELD IF NOT EXISTS namespace  ON TABLE operator_pref TYPE string;
    // Operator preferences are arbitrary JSON maps written by the UI; a strict
    // `TYPE object` rejects every nested key (e.g. payload.mode). OVERWRITE so
    // databases created by older builds are widened on the next startup too.
    DEFINE FIELD OVERWRITE payload    ON TABLE operator_pref TYPE object FLEXIBLE DEFAULT {};
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE operator_pref TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS operator_pref_unique_idx ON TABLE operator_pref FIELDS owner_id, namespace UNIQUE;

    DEFINE TABLE IF NOT EXISTS read_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS channel    ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_id   ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS seen_at    ON TABLE read_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE read_cursor TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS read_cursor_unique_idx ON TABLE read_cursor FIELDS owner_id, channel, scope_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS plugin_state SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE plugin_state TYPE string;
    DEFINE FIELD IF NOT EXISTS plugin_id  ON TABLE plugin_state TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled    ON TABLE plugin_state TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS config_json ON TABLE plugin_state TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE plugin_state TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS plugin_state_unique_idx ON TABLE plugin_state FIELDS owner_id, plugin_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS prompt_template SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS kind       ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS name       ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS body_md    ON TABLE prompt_template TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE prompt_template TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS prompt_template_unique_idx ON TABLE prompt_template FIELDS owner_id, kind, name UNIQUE;

    DEFINE TABLE IF NOT EXISTS recipe_doc SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id    ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS slug        ON TABLE recipe_doc TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS title       ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS prompt      ON TABLE recipe_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS params_json ON TABLE recipe_doc TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at  ON TABLE recipe_doc TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS recipe_doc_unique_idx ON TABLE recipe_doc FIELDS owner_id, slug UNIQUE;
    DEFINE INDEX IF NOT EXISTS recipe_doc_title_bm25 ON TABLE recipe_doc FIELDS title FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS recipe_doc_desc_bm25  ON TABLE recipe_doc FIELDS description FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS recipe_doc_prompt_bm25 ON TABLE recipe_doc FIELDS prompt FULLTEXT ANALYZER phoenix_prose BM25;

    DEFINE TABLE IF NOT EXISTS learning_entry SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id      ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS entry_id      ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS kind          ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS title         ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS body          ON TABLE learning_entry TYPE string;
    DEFINE FIELD IF NOT EXISTS metadata_json ON TABLE learning_entry TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at    ON TABLE learning_entry TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS learning_entry_unique_idx ON TABLE learning_entry FIELDS owner_id, entry_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_entry_title_bm25 ON TABLE learning_entry FIELDS title FULLTEXT ANALYZER phoenix_prose BM25;
    DEFINE INDEX IF NOT EXISTS learning_entry_body_bm25  ON TABLE learning_entry FIELDS body FULLTEXT ANALYZER phoenix_prose BM25;

    DEFINE TABLE IF NOT EXISTS roaming_node SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id     ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS node_id      ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS kind         ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE roaming_node TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at   ON TABLE roaming_node TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS roaming_node_unique_idx ON TABLE roaming_node FIELDS owner_id, kind, node_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS trusts_peer TYPE RELATION IN roaming_node OUT roaming_node SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS trust_level ON TABLE trusts_peer TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at  ON TABLE trusts_peer TYPE datetime DEFAULT time::now();

    DEFINE TABLE IF NOT EXISTS workflow_gate SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id     ON TABLE workflow_gate TYPE string;
    DEFINE FIELD IF NOT EXISTS gate_id      ON TABLE workflow_gate TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE workflow_gate TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at   ON TABLE workflow_gate TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS workflow_gate_unique_idx ON TABLE workflow_gate FIELDS owner_id, gate_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS lane_state SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id     ON TABLE lane_state TYPE string;
    DEFINE FIELD IF NOT EXISTS lane_id      ON TABLE lane_state TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE lane_state TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at   ON TABLE lane_state TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS lane_state_unique_idx ON TABLE lane_state FIELDS owner_id, lane_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS learned_from TYPE RELATION IN learning_entry OUT skill_doc|session SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE learned_from TYPE datetime DEFAULT time::now();

    DEFINE TABLE IF NOT EXISTS unification_audit SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS kind       ON TABLE unification_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS target_id  ON TABLE unification_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS event_name ON TABLE unification_audit TYPE string;
    -- Older audit rows may predate owner scoping; preserve them as unowned
    -- instead of rejecting the entire schema migration when type is tightened.
    DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE unification_audit TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS at         ON TABLE unification_audit TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS unification_audit_at_idx ON TABLE unification_audit FIELDS kind, at;
    DEFINE INDEX IF NOT EXISTS unification_audit_owner_at_idx ON TABLE unification_audit FIELDS owner_id, at;

    DEFINE EVENT IF NOT EXISTS skill_doc_audit_event ON TABLE skill_doc
        WHEN $event IN ['CREATE', 'UPDATE'] THEN {
            CREATE unification_audit SET
                kind = 'skill_doc',
                owner_id = $after.owner_id,
                target_id = $after.slug,
                event_name = $event,
                at = time::now();
        };

    DEFINE EVENT IF NOT EXISTS soul_doc_audit_event ON TABLE soul_doc
        WHEN $event IN ['CREATE', 'UPDATE'] THEN {
            CREATE unification_audit SET
                kind = 'soul_doc',
                owner_id = $after.owner_id,
                target_id = string::concat($after.kind, ':', $after.scope_id),
                event_name = $event,
                at = time::now();
        };
