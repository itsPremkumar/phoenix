-- Artifact lineage: hash-linked provenance for every generated file.
--
-- Each row records one write of one path: the SHA-256 of the content that was written, the
-- digest of the content that was there before, and the run and tool that produced it. The
-- chain lets an operator answer "how did this file get this content" without trusting the
-- agent that wrote it.
CREATE TABLE IF NOT EXISTS artifact_lineage (
    id TEXT PRIMARY KEY,
    thread_id TEXT,
    run_id TEXT,
    path TEXT NOT NULL,
    kind TEXT NOT NULL,
    digest TEXT NOT NULL,
    previous_digest TEXT,
    tool TEXT,
    bytes INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_artifact_lineage_path ON artifact_lineage(path, created_at);
CREATE INDEX IF NOT EXISTS idx_artifact_lineage_run ON artifact_lineage(run_id);
CREATE INDEX IF NOT EXISTS idx_artifact_lineage_thread ON artifact_lineage(thread_id);
