-- The second wave of the agent-memory system: affect, reinforcement, procedure
-- outcomes and a temporal knowledge graph.
--
-- The first wave (migration 0027) gave every record a typed identity, a provenance
-- chain and a lifecycle. This wave gives it the dimensions a memory actually needs
-- once it has been used a few times:
--
--   affect_valence   the emotional tone of the record, in [-1, 1]. Negative is
--                    unpleasant. A memory about a failed deployment is not the same
--                    kind of thing as a memory about a preference.
--   affect_arousal   how strongly the record is felt, in [0, 1]. A high-arousal
--                    record is worth keeping even when it is old.
--   success_count    how many times a procedure was followed successfully.
--   failure_count    how many times it was followed unsuccessfully.
--   last_reinforced_at when the record was last used, which resets its decay.
--
-- The knowledge graph becomes temporal: an edge may only hold between two instants,
-- so a recall can ask what the agent believed *at a point in time* rather than only
-- what it believes now.

ALTER TABLE memory_items ADD COLUMN affect_valence REAL NOT NULL DEFAULT 0.0;
ALTER TABLE memory_items ADD COLUMN affect_arousal REAL NOT NULL DEFAULT 0.0;
ALTER TABLE memory_items ADD COLUMN success_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memory_items ADD COLUMN failure_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memory_items ADD COLUMN last_reinforced_at TEXT;

CREATE INDEX IF NOT EXISTS idx_memory_affect ON memory_items(affect_valence, affect_arousal);

ALTER TABLE memory_relations ADD COLUMN valid_from TEXT;
ALTER TABLE memory_relations ADD COLUMN valid_to TEXT;

CREATE INDEX IF NOT EXISTS idx_memory_relations_validity
    ON memory_relations(from_id, valid_from, valid_to);
