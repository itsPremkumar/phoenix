-- 0072_capability_ledger (up)
--
-- Durable storage for every Alpha-parity capability: one record table and one
-- append-only journal. Idempotent: safe to re-apply on an existing datastore.
--
-- Apply:  surreal sql --ns phoenix --db phoenix --file 0072_capability_ledger.up.surql
-- Revert: 0072_capability_ledger.down.surql (drops both tables and their data)

DEFINE TABLE IF NOT EXISTS capability_record SCHEMAFULL CHANGEFEED 30d;
DEFINE FIELD IF NOT EXISTS collection ON TABLE capability_record TYPE string;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE capability_record TYPE string;
DEFINE FIELD IF NOT EXISTS owner_id ON TABLE capability_record TYPE string;
DEFINE FIELD IF NOT EXISTS state ON TABLE capability_record TYPE string;
DEFINE FIELD IF NOT EXISTS version ON TABLE capability_record TYPE int;
DEFINE FIELD IF NOT EXISTS body_json ON TABLE capability_record TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE capability_record TYPE datetime;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE capability_record TYPE datetime;
DEFINE INDEX IF NOT EXISTS capability_record_owner ON TABLE capability_record FIELDS owner_id, collection, record_id UNIQUE;
DEFINE INDEX IF NOT EXISTS capability_record_state ON TABLE capability_record FIELDS owner_id, collection, state;

DEFINE TABLE IF NOT EXISTS capability_event SCHEMAFULL CHANGEFEED 30d;
DEFINE FIELD IF NOT EXISTS event_id ON TABLE capability_event TYPE string;
DEFINE FIELD IF NOT EXISTS collection ON TABLE capability_event TYPE string;
DEFINE FIELD IF NOT EXISTS record_id ON TABLE capability_event TYPE string;
DEFINE FIELD IF NOT EXISTS owner_id ON TABLE capability_event TYPE string;
DEFINE FIELD IF NOT EXISTS seq ON TABLE capability_event TYPE int;
DEFINE FIELD IF NOT EXISTS kind ON TABLE capability_event TYPE string;
DEFINE FIELD IF NOT EXISTS body_json ON TABLE capability_event TYPE string;
DEFINE FIELD IF NOT EXISTS at ON TABLE capability_event TYPE datetime;
DEFINE INDEX IF NOT EXISTS capability_event_event ON TABLE capability_event FIELDS event_id UNIQUE;
DEFINE INDEX IF NOT EXISTS capability_event_seq ON TABLE capability_event FIELDS owner_id, collection, record_id, seq UNIQUE;