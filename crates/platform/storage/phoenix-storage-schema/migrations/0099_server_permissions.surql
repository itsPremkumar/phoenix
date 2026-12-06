-- Phoenix schema migration: 0099_server_permissions.surql (source: SERVER_PERMISSIONS_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE OVERWRITE memory_item SCHEMAFULL CHANGEFEED 30d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_company_document SCHEMAFULL CHANGEFEED 90d
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE project SCHEMAFULL
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE project_decision SCHEMAFULL
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE project_handoff SCHEMAFULL
        PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    