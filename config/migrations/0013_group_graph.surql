-- Phoenix schema migration: 0013_group_graph.surql (source: GROUP_GRAPH_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS phoenix_group SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS description ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS policy ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_group TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE phoenix_group TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS phoenix_group_record_id ON TABLE phoenix_group FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_name ON TABLE phoenix_group FIELDS name UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_group_parent SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS group_id ON TABLE phoenix_group_parent TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE phoenix_group_parent TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE phoenix_group_parent TYPE string;
    DEFINE FIELD IF NOT EXISTS authority_scope ON TABLE phoenix_group_parent TYPE option<string> VALUE IF kind = 'authority' { group_id } ELSE { NONE };
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group_parent TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_group_parent_unique ON TABLE phoenix_group_parent FIELDS group_id, parent_id, kind UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_parent_authority ON TABLE phoenix_group_parent FIELDS authority_scope UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_parent_list ON TABLE phoenix_group_parent FIELDS group_id, kind, created_at;

    DEFINE TABLE IF NOT EXISTS phoenix_group_relay SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS from_group_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS to_group_id ON TABLE phoenix_group_relay TYPE string;
    DEFINE FIELD IF NOT EXISTS forwarded_from ON TABLE phoenix_group_relay TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS hops ON TABLE phoenix_group_relay TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group_relay TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_group_relay_record_id ON TABLE phoenix_group_relay FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_relay_hop ON TABLE phoenix_group_relay FIELDS message_id, hops UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_group_document SCHEMALESS CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_group_document TYPE string;
    DEFINE FIELD IF NOT EXISTS domain ON TABLE phoenix_group_document TYPE string;
    DEFINE FIELD IF NOT EXISTS group_id ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key1 ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key2 ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS key3 ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE phoenix_group_document TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS order_num ON TABLE phoenix_group_document TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_group_document TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_group_document TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_record ON TABLE phoenix_group_document FIELDS domain, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_group ON TABLE phoenix_group_document FIELDS domain, group_id, created_at;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_key1 ON TABLE phoenix_group_document FIELDS domain, group_id, key1;
    DEFINE INDEX IF NOT EXISTS phoenix_group_document_order ON TABLE phoenix_group_document FIELDS domain, group_id, order_num;
