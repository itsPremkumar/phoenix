-- Self-evolution: experiments, candidates, evaluations, traces and version history.
--
-- The records here are immutable history. A candidate's body, the score it earned and the
-- evaluation that produced the score are written once and never edited, so a promotion
-- decision can always be reconstructed from the database alone.
--
-- `evolution_versions` is the separate, append-only version history of the *live* artifact.
-- It exists so a promotion can be undone: the previous body is always present.

CREATE TABLE IF NOT EXISTS evolution_experiments (
    id TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL,
    target_name TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running',
    stage TEXT NOT NULL DEFAULT 'starting',
    iteration INTEGER NOT NULL DEFAULT 0,
    config_json TEXT NOT NULL DEFAULT '{}',
    dataset_source TEXT,
    baseline_score REAL,
    best_score REAL,
    owner_id TEXT,
    error TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_evolution_experiments_target
    ON evolution_experiments(target_kind, target_name, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_evolution_experiments_status
    ON evolution_experiments(status, created_at DESC);

-- One candidate version. `body` is the artifact text; it is never executed, only compared.
CREATE TABLE IF NOT EXISTS evolution_candidates (
    id TEXT PRIMARY KEY,
    experiment_id TEXT NOT NULL,
    iteration INTEGER NOT NULL DEFAULT 0,
    target_kind TEXT NOT NULL,
    target_name TEXT NOT NULL,
    body TEXT NOT NULL,
    parent_id TEXT,
    state TEXT NOT NULL DEFAULT 'proposed',
    score_json TEXT,
    composite REAL,
    constraints_json TEXT NOT NULL DEFAULT '[]',
    rejection_reason TEXT,
    rationale TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_evolution_candidates_experiment
    ON evolution_candidates(experiment_id, iteration, created_at);
CREATE INDEX IF NOT EXISTS idx_evolution_candidates_target
    ON evolution_candidates(target_kind, target_name, created_at DESC);

-- The score a candidate earned on a dataset, with the metrics behind it.
CREATE TABLE IF NOT EXISTS evolution_evaluations (
    id TEXT PRIMARY KEY,
    experiment_id TEXT NOT NULL,
    candidate_id TEXT,
    dataset_name TEXT NOT NULL DEFAULT 'default',
    split TEXT NOT NULL DEFAULT 'all',
    examples INTEGER NOT NULL DEFAULT 0,
    score REAL NOT NULL DEFAULT 0.0,
    metrics_json TEXT NOT NULL DEFAULT '{}',
    report_json TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_evolution_evaluations_experiment
    ON evolution_evaluations(experiment_id, created_at);

-- The examples a run was measured against, so a benchmark can be reproduced.
CREATE TABLE IF NOT EXISTS evolution_examples (
    id TEXT PRIMARY KEY,
    experiment_id TEXT NOT NULL,
    dataset_name TEXT NOT NULL DEFAULT 'default',
    split TEXT NOT NULL DEFAULT 'train',
    source TEXT NOT NULL DEFAULT 'synthetic',
    task_input TEXT NOT NULL,
    expected_behavior TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_evolution_examples_experiment
    ON evolution_examples(experiment_id, split);

-- The structured trace of one attempt: the evidence a reflection acts on.
CREATE TABLE IF NOT EXISTS evolution_traces (
    id TEXT PRIMARY KEY,
    experiment_id TEXT NOT NULL,
    candidate_id TEXT,
    example_id TEXT,
    success INTEGER NOT NULL DEFAULT 0,
    score REAL NOT NULL DEFAULT 0.0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    retries INTEGER NOT NULL DEFAULT 0,
    trace_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_evolution_traces_experiment
    ON evolution_traces(experiment_id, created_at);

-- The append-only version history of a live artifact. `live` marks the current version.
CREATE TABLE IF NOT EXISTS evolution_versions (
    id TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL,
    target_name TEXT NOT NULL,
    version INTEGER NOT NULL,
    body TEXT NOT NULL,
    live INTEGER NOT NULL DEFAULT 0,
    source_candidate_id TEXT,
    note TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_evolution_versions_unique
    ON evolution_versions(target_kind, target_name, version);
CREATE INDEX IF NOT EXISTS idx_evolution_versions_live
    ON evolution_versions(target_kind, target_name, live);

-- The decisions a human (or an automatic gate) made about a candidate.
CREATE TABLE IF NOT EXISTS evolution_decisions (
    id TEXT PRIMARY KEY,
    experiment_id TEXT NOT NULL,
    candidate_id TEXT,
    decision TEXT NOT NULL,
    reason TEXT,
    decided_by TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_evolution_decisions_experiment
    ON evolution_decisions(experiment_id, created_at);
