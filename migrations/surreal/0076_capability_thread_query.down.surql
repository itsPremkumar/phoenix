-- 0076_capability_thread_query (down)
--
-- Removes only the denormalized lookup projection and its index. Canonical
-- capability JSON and journal records remain intact.

REMOVE INDEX IF EXISTS capability_doc_thread ON TABLE capability_doc;
REMOVE FIELD IF EXISTS thread_id ON TABLE capability_doc;
