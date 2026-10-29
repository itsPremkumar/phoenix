-- 0076_capability_thread_query (up)
--
-- Adds an indexed thread_id projection to the capability ledger so thread-owned
-- lists are filtered in SurrealDB before the requested limit is applied. The
-- canonical payload stays in body_json; the projection is rebuilt on every write.
-- Existing subagent batches are backfilled without changing their payloads.

DEFINE FIELD IF NOT EXISTS thread_id ON TABLE capability_doc TYPE option<string>;
UPDATE capability_doc
SET thread_id = encoding::json::decode(body_json).thread_id
WHERE collection = 'thread_subagent_batch' AND thread_id = NONE;
DEFINE INDEX IF NOT EXISTS capability_doc_thread ON TABLE capability_doc
    FIELDS owner_id, collection, thread_id, updated_at;
