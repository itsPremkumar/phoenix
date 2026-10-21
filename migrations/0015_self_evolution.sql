CREATE TABLE IF NOT EXISTS evolution_runs (
    id TEXT PRIMARY KEY,
    target TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    report_json TEXT
);

CREATE TABLE IF NOT EXISTS evolution_candidates (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES evolution_runs(id),
    target TEXT NOT NULL,
    content TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    score_json TEXT NOT NULL,
    feedback TEXT NOT NULL,
    approved INTEGER NOT NULL DEFAULT 0,
    promoted INTEGER NOT NULL DEFAULT 0,
    baseline_sha256 TEXT NOT NULL DEFAULT '',
    previous_content TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS evolution_candidates_target
    ON evolution_candidates(target, created_at);

CREATE TRIGGER IF NOT EXISTS evolution_candidate_immutable_fields
BEFORE UPDATE OF run_id, target, content, sha256, score_json, feedback, baseline_sha256, created_at
ON evolution_candidates
BEGIN
    SELECT RAISE(ABORT, 'evolution candidate provenance is immutable');
END;

CREATE TRIGGER IF NOT EXISTS evolution_candidate_no_delete
BEFORE DELETE ON evolution_candidates
BEGIN
    SELECT RAISE(ABORT, 'evolution candidate records are immutable');
END;
