-- 0074_war_rooms (up)
-- Durable war rooms and their contribution transcript. Idempotent and copy-safe.
DEFINE TABLE IF NOT EXISTS war_room SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE war_room TYPE string;
DEFINE FIELD IF NOT EXISTS owner_id ON TABLE war_room TYPE string;
DEFINE FIELD IF NOT EXISTS question ON TABLE war_room TYPE string;
DEFINE FIELD IF NOT EXISTS policy ON TABLE war_room TYPE string;
DEFINE FIELD IF NOT EXISTS state ON TABLE war_room TYPE string;
DEFINE FIELD IF NOT EXISTS rounds ON TABLE war_room TYPE int;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE war_room TYPE string;
DEFINE FIELD IF NOT EXISTS closed_at ON TABLE war_room TYPE option<string>;
DEFINE INDEX IF NOT EXISTS war_room_owner_record ON TABLE war_room FIELDS owner_id, record_id UNIQUE;
DEFINE INDEX IF NOT EXISTS war_room_owner_state ON TABLE war_room FIELDS owner_id, state, created_at;

DEFINE TABLE IF NOT EXISTS war_room_contribution SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE war_room_contribution TYPE string;
DEFINE FIELD IF NOT EXISTS owner_id ON TABLE war_room_contribution TYPE string;
DEFINE FIELD IF NOT EXISTS room_id ON TABLE war_room_contribution TYPE string;
DEFINE FIELD IF NOT EXISTS round ON TABLE war_room_contribution TYPE int;
DEFINE FIELD IF NOT EXISTS author ON TABLE war_room_contribution TYPE string;
DEFINE FIELD IF NOT EXISTS stance ON TABLE war_room_contribution TYPE string;
DEFINE FIELD IF NOT EXISTS body ON TABLE war_room_contribution TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE war_room_contribution TYPE string;
DEFINE INDEX IF NOT EXISTS war_room_contribution_owner_record ON TABLE war_room_contribution FIELDS owner_id, record_id UNIQUE;
DEFINE INDEX IF NOT EXISTS war_room_contribution_room_round ON TABLE war_room_contribution FIELDS owner_id, room_id, round, created_at;
