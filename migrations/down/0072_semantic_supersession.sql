-- Reversal for 0072_semantic_supersession.sql.
DROP INDEX IF EXISTS idx_memory_semantic_superseded_by;
ALTER TABLE memory_semantic DROP COLUMN superseded_by;
