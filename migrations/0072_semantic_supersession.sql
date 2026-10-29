-- Record the winner for cognitively superseded semantic facts.
-- Reversible: migrations/down/0072_semantic_supersession.sql.
ALTER TABLE memory_semantic ADD COLUMN superseded_by TEXT;
CREATE INDEX IF NOT EXISTS idx_memory_semantic_superseded_by
    ON memory_semantic(scope, superseded_by)
    WHERE superseded_by IS NOT NULL;
