-- Phoenix schema migration: 0105_agent_workspace.surql
-- Agent workspace presentation state: user sections and a typed roster row per
-- (owner, bot). Append-only; 0101-0104 are never edited.
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_section SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_section TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_section TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE bot_section TYPE string;
    DEFINE FIELD IF NOT EXISTS sort_order ON TABLE bot_section TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_section TYPE datetime DEFAULT time::now();
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_section TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS bot_section_owner_name ON TABLE bot_section FIELDS owner_id, name UNIQUE;

-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_roster SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE bot_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS section_id ON TABLE bot_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS hidden ON TABLE bot_roster TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS pinned ON TABLE bot_roster TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS sort_order ON TABLE bot_roster TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS is_default ON TABLE bot_roster TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS title ON TABLE bot_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS description ON TABLE bot_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_roster TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS bot_roster_owner_bot ON TABLE bot_roster FIELDS owner_id, bot_name UNIQUE;
    DEFINE INDEX IF NOT EXISTS bot_roster_owner_section ON TABLE bot_roster FIELDS owner_id, section_id, sort_order;
