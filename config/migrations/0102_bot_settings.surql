-- Phoenix schema migration: 0102_bot_settings.surql
-- Per-bot settings: one durable row per (owner, bot, section). The API
-- validates each section before it is stored; this table only guarantees the
-- envelope shape and one row per section, so reads never need defaults.
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_settings SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_settings TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_settings TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_settings TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE bot_settings TYPE string;
    DEFINE FIELD IF NOT EXISTS section ON TABLE bot_settings TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE bot_settings TYPE object FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS version ON TABLE bot_settings TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_settings TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS bot_settings_owner_bot_section ON TABLE bot_settings FIELDS owner_id, bot_name, section UNIQUE;
