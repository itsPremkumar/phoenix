-- Phoenix schema migration: 0006_company_os.surql (source: COMPANY_OS_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS phoenix_company_document SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_company_document TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_company_document TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE phoenix_company_document TYPE int ASSERT $value > 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE phoenix_company_document TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_company_document TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_company_document_owner_company ON TABLE phoenix_company_document FIELDS owner_id, company_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS phoenix_company_tick SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_company_tick TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_company_tick TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS tick_id ON TABLE phoenix_company_tick TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE phoenix_company_tick TYPE float;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_company_tick TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_company_tick_identity ON TABLE phoenix_company_tick FIELDS owner_id, company_id, tick_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_company_tick_recent ON TABLE phoenix_company_tick FIELDS owner_id, company_id, started_at;

    DEFINE TABLE IF NOT EXISTS phoenix_company_figure SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE phoenix_company_figure TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE phoenix_company_figure TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS figure_id ON TABLE phoenix_company_figure TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS basis ON TABLE phoenix_company_figure TYPE string ASSERT $value IN ['actual', 'budgeted', 'projected', 'quote'];
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE phoenix_company_figure TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE phoenix_company_figure TYPE string;
    DEFINE INDEX IF NOT EXISTS phoenix_company_figure_identity ON TABLE phoenix_company_figure FIELDS owner_id, company_id, figure_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_company_figure_recent ON TABLE phoenix_company_figure FIELDS owner_id, company_id, recorded_at;
    DEFINE INDEX IF NOT EXISTS phoenix_company_figure_basis ON TABLE phoenix_company_figure FIELDS owner_id, company_id, basis, recorded_at;
