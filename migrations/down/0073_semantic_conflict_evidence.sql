-- Reversal for 0073_semantic_conflict_evidence.sql.
-- Export this evidence before rollback if its audit history must be retained.
DROP INDEX IF EXISTS idx_semantic_conflict_scope_created;
DROP INDEX IF EXISTS idx_semantic_conflict_scope_evidence;
DROP TABLE IF EXISTS memory_semantic_conflicts;
