-- Phoenix schema migration: 0118_desktop_embodiment.surql
--
-- Durable records for the desktop embodiment plugin family (design:
-- docs/superpowers/specs/2026-12-17-desktop-embodiment-design.md, section
-- "SurrealDB records"): one row per session, observation, action, approval
-- and annotation.
--
-- Observations are METADATA only. `artifact_ref` is a pointer to a recorded
-- artifact (path/URI/digest), never frame bytes, and no frame/blob field is
-- defined here - the tables are SCHEMAFULL, so one cannot be stored. Recorded
-- artifacts expire after 7 days, so the observation changefeed is short (7d)
-- while session/action history is kept longer and approvals are audit-grade.
--
-- Every table is SCHEMAFULL with PERMISSIONS NONE: repositories reach them
-- through the trusted engine connection and scope every query by owner_id.
-- Only additive DDL (IF NOT EXISTS) is used, so re-running against a deployed
-- database is a no-op.

-- @phoenix-statement

DEFINE TABLE IF NOT EXISTS desktop_session SCHEMAFULL
    CHANGEFEED 30d
    PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE desktop_session TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 128;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE desktop_session TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS platform ON TABLE desktop_session TYPE string
        ASSERT $value IN ['windows', 'linux', 'macos'];
    DEFINE FIELD IF NOT EXISTS backend ON TABLE desktop_session TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 64;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE desktop_session TYPE datetime;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE desktop_session TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE desktop_session TYPE string
        ASSERT $value IN ['idle', 'active', 'paused', 'reviewing', 'editing', 'terminated'];
    DEFINE FIELD IF NOT EXISTS model_roles ON TABLE desktop_session TYPE object FLEXIBLE DEFAULT {};
    DEFINE INDEX IF NOT EXISTS desktop_session_record ON TABLE desktop_session FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS desktop_session_owner_started ON TABLE desktop_session FIELDS owner_id, started_at;

-- @phoenix-statement

DEFINE TABLE IF NOT EXISTS desktop_observation SCHEMAFULL
    CHANGEFEED 7d
    PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE desktop_observation TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 128;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE desktop_observation TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS session ON TABLE desktop_observation TYPE record<desktop_session>;
    DEFINE FIELD IF NOT EXISTS observation_id ON TABLE desktop_observation TYPE int
        ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS bounds ON TABLE desktop_observation TYPE object FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS monitors ON TABLE desktop_observation TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS window ON TABLE desktop_observation TYPE option<string>
        ASSERT $value = NONE OR string::len($value) <= 512;
    -- A reference is a pointer, not payload: bounded and non-empty when set.
    DEFINE FIELD IF NOT EXISTS artifact_ref ON TABLE desktop_observation TYPE option<string>
        ASSERT $value = NONE OR (string::len($value) > 0 AND string::len($value) <= 1024);
    DEFINE FIELD IF NOT EXISTS at ON TABLE desktop_observation TYPE datetime;
    DEFINE INDEX IF NOT EXISTS desktop_observation_record ON TABLE desktop_observation FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS desktop_observation_session ON TABLE desktop_observation FIELDS owner_id, session, observation_id;
    DEFINE INDEX IF NOT EXISTS desktop_observation_at ON TABLE desktop_observation FIELDS at;

-- @phoenix-statement

DEFINE TABLE IF NOT EXISTS desktop_action SCHEMAFULL
    CHANGEFEED 30d
    PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE desktop_action TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 128;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE desktop_action TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS session ON TABLE desktop_action TYPE record<desktop_session>;
    DEFINE FIELD IF NOT EXISTS observation_id ON TABLE desktop_action TYPE int
        ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS action ON TABLE desktop_action TYPE object FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS target ON TABLE desktop_action TYPE option<object> FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE desktop_action TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 64;
    DEFINE FIELD IF NOT EXISTS latency_ms ON TABLE desktop_action TYPE option<int>
        ASSERT $value = NONE OR $value >= 0;
    DEFINE FIELD IF NOT EXISTS at ON TABLE desktop_action TYPE datetime;
    DEFINE INDEX IF NOT EXISTS desktop_action_record ON TABLE desktop_action FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS desktop_action_session ON TABLE desktop_action FIELDS owner_id, session, at;

-- @phoenix-statement

DEFINE TABLE IF NOT EXISTS desktop_approval SCHEMAFULL
    CHANGEFEED 365d
    PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE desktop_approval TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 128;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE desktop_approval TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS session ON TABLE desktop_approval TYPE record<desktop_session>;
    DEFINE FIELD IF NOT EXISTS review_id ON TABLE desktop_approval TYPE int
        ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE desktop_approval TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 4096;
    DEFINE FIELD IF NOT EXISTS decision ON TABLE desktop_approval TYPE string
        ASSERT $value IN ['pending', 'approved', 'denied', 'cancelled', 'expired'];
    DEFINE FIELD IF NOT EXISTS principal ON TABLE desktop_approval TYPE string
        ASSERT string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS at ON TABLE desktop_approval TYPE datetime;
    DEFINE INDEX IF NOT EXISTS desktop_approval_record ON TABLE desktop_approval FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS desktop_approval_review ON TABLE desktop_approval FIELDS owner_id, session, review_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS desktop_approval_session ON TABLE desktop_approval FIELDS owner_id, session, at;

-- @phoenix-statement

DEFINE TABLE IF NOT EXISTS desktop_annotation SCHEMAFULL
    CHANGEFEED 30d
    PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE desktop_annotation TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 128;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE desktop_annotation TYPE string
        ASSERT string::len($value) > 0 AND string::len($value) <= 256;
    DEFINE FIELD IF NOT EXISTS session ON TABLE desktop_annotation TYPE record<desktop_session>;
    DEFINE FIELD IF NOT EXISTS shapes ON TABLE desktop_annotation TYPE array<object> FLEXIBLE DEFAULT [];
    DEFINE FIELD IF NOT EXISTS at ON TABLE desktop_annotation TYPE datetime;
    DEFINE INDEX IF NOT EXISTS desktop_annotation_record ON TABLE desktop_annotation FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS desktop_annotation_session ON TABLE desktop_annotation FIELDS owner_id, session, at;
