-- The workflow engine: durable plan graphs, runs, triggers and quarantine.
--
-- A workflow is a reusable plan graph. A run is one execution of a plan at a specific
-- version. Nodes advance through a persisted state machine, so a run survives a restart and
-- can be replayed, forked or compensated.
--
-- A project is the tenant unit of work. It owns a constitution, decisions, locks, handoffs,
-- conflicts, checkpoints and epistemic claims, and it binds goals to workflows.

-- ---- workflows -----------------------------------------------------------

CREATE TABLE IF NOT EXISTS workflows (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    -- The plan graph, as JSON: {"nodes": {...}, "edges": [...]}.
    graph TEXT NOT NULL DEFAULT '{}',
    -- The executor that runs a node.
    executor TEXT NOT NULL DEFAULT 'default',
    state TEXT NOT NULL DEFAULT 'draft',
    owner_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_workflows_name ON workflows(name);
CREATE INDEX IF NOT EXISTS idx_workflows_owner ON workflows(owner_id, created_at);

CREATE TABLE IF NOT EXISTS workflow_plans (
    id TEXT PRIMARY KEY,
    workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    graph TEXT NOT NULL DEFAULT '{}',
    -- The criteria a plan must satisfy, as JSON.
    criteria TEXT NOT NULL DEFAULT '[]',
    state TEXT NOT NULL DEFAULT 'draft',
    author TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    approved_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_workflow_plans_version
    ON workflow_plans(workflow_id, version);

CREATE TABLE IF NOT EXISTS workflow_runs (
    id TEXT PRIMARY KEY,
    workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
    plan_version INTEGER NOT NULL DEFAULT 1,
    project_id TEXT,
    state TEXT NOT NULL DEFAULT 'created',
    -- The node currently executing.
    current_node TEXT,
    -- The node results, as JSON.
    results TEXT NOT NULL DEFAULT '{}',
    -- The signals the run has received, as JSON.
    signals TEXT NOT NULL DEFAULT '[]',
    -- The recorded events, as JSON.
    events TEXT NOT NULL DEFAULT '[]',
    -- The drift between the plan and the execution, as JSON.
    drift TEXT NOT NULL DEFAULT '{}',
    error TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    started_at TEXT,
    ended_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_workflow_runs_state ON workflow_runs(state);
CREATE INDEX IF NOT EXISTS idx_workflow_runs_workflow ON workflow_runs(workflow_id, created_at);

CREATE TABLE IF NOT EXISTS workflow_run_events (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    node TEXT,
    message TEXT,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_workflow_run_events_seq
    ON workflow_run_events(run_id, seq);

CREATE TABLE IF NOT EXISTS workflow_triggers (
    id TEXT PRIMARY KEY,
    workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
    kind TEXT NOT NULL DEFAULT 'cron',
    -- The cron expression or event pattern.
    pattern TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    -- The next time the trigger is due.
    due_at TEXT,
    -- The last time the trigger fired.
    last_fired_at TEXT,
    state TEXT NOT NULL DEFAULT 'armed',
    payload TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_workflow_triggers_due ON workflow_triggers(state, due_at);

CREATE TABLE IF NOT EXISTS workflow_quarantine (
    id TEXT PRIMARY KEY,
    workflow_id TEXT,
    run_id TEXT,
    kind TEXT NOT NULL,
    reason TEXT NOT NULL,
    payload TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'quarantined',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_workflow_quarantine_state ON workflow_quarantine(state, created_at);

CREATE TABLE IF NOT EXISTS workflow_worktrees (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
    node TEXT NOT NULL,
    path TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'held',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    released_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_workflow_worktrees_run ON workflow_worktrees(run_id, node);

-- ---- projects ------------------------------------------------------------

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    -- The project constitution: the rules the project operates under.
    constitution TEXT NOT NULL DEFAULT '{}',
    -- The project phase: planning | building | verifying | complete.
    phase TEXT NOT NULL DEFAULT 'planning',
    state TEXT NOT NULL DEFAULT 'active',
    owner_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    archived_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_projects_name ON projects(name);
CREATE INDEX IF NOT EXISTS idx_projects_owner ON projects(owner_id, created_at);

CREATE TABLE IF NOT EXISTS project_decisions (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    detail TEXT,
    -- The alternatives that were considered, as JSON.
    options TEXT NOT NULL DEFAULT '[]',
    state TEXT NOT NULL DEFAULT 'proposed',
    author TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    decided_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_project_decisions_project
    ON project_decisions(project_id, created_at);

CREATE TABLE IF NOT EXISTS project_locks (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    resource TEXT NOT NULL,
    holder TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'held',
    detail TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    released_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_project_locks_resource
    ON project_locks(project_id, resource);

CREATE TABLE IF NOT EXISTS project_lock_requests (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    resource TEXT NOT NULL,
    requester TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    reason TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_project_lock_requests_project
    ON project_lock_requests(project_id, state);

CREATE TABLE IF NOT EXISTS project_handoffs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    from_agent TEXT NOT NULL,
    to_agent TEXT NOT NULL,
    summary TEXT NOT NULL,
    context TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    accepted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_project_handoffs_project
    ON project_handoffs(project_id, created_at);

CREATE TABLE IF NOT EXISTS project_conflicts (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    subject TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'open',
    resolution TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_project_conflicts_project
    ON project_conflicts(project_id, state);

CREATE TABLE IF NOT EXISTS project_checkpoints (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    label TEXT,
    state TEXT NOT NULL DEFAULT '{}',
    -- The diff against the previous checkpoint, as JSON.
    diff TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_project_checkpoints_project
    ON project_checkpoints(project_id, created_at);

CREATE TABLE IF NOT EXISTS project_claims (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    claim TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '{}',
    -- asserted | supported | refuted
    state TEXT NOT NULL DEFAULT 'asserted',
    author TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_project_claims_project
    ON project_claims(project_id, created_at);

CREATE TABLE IF NOT EXISTS project_evidence (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    claim_id TEXT NOT NULL REFERENCES project_claims(id) ON DELETE CASCADE,
    kind TEXT NOT NULL DEFAULT 'note',
    detail TEXT NOT NULL DEFAULT '{}',
    author TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_project_evidence_claim ON project_evidence(claim_id, created_at);

CREATE TABLE IF NOT EXISTS project_approvals (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    subject TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'pending',
    decided_by TEXT,
    decision TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    decided_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_project_approvals_project
    ON project_approvals(project_id, state);

CREATE TABLE IF NOT EXISTS project_crew (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    agent TEXT NOT NULL,
    role TEXT,
    state TEXT NOT NULL DEFAULT 'active',
    joined_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (project_id, agent)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS project_presence (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    agent TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'offline',
    last_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (project_id, agent)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS project_events (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    actor TEXT,
    message TEXT,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_project_events_seq ON project_events(project_id, seq);

CREATE TABLE IF NOT EXISTS project_trajectories (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    goal_id TEXT NOT NULL,
    step INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_project_trajectories_goal
    ON project_trajectories(project_id, goal_id, step);

CREATE TABLE IF NOT EXISTS project_goals (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    description TEXT,
    state TEXT NOT NULL DEFAULT 'draft',
    parent_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    completed_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_project_goals_project
    ON project_goals(project_id, created_at);
