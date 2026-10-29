-- 0077_capability_recovery_index (down)
--
-- Removes only the additive recovery lookup index. Capability records and
-- lifecycle journals remain unchanged.

REMOVE INDEX IF EXISTS capability_doc_recovery ON TABLE capability_doc;
