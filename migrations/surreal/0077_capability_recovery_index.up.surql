-- 0077_capability_recovery_index (up)
--
-- Supports the internal paginated worker scan across owners by collection and
-- lifecycle state. The scan returns only internal recovery records and is never
-- mounted as a caller-facing query.

DEFINE INDEX IF NOT EXISTS capability_doc_recovery ON TABLE capability_doc
    FIELDS collection, state, updated_at, owner_id, record_id;
