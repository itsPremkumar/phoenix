-- Notifications, benchmark results and pending credentials.
--
-- Notifications are the operator's inbox: the runtime raises one when something needs a
-- decision. Benchmarks record what a suite produced. Credentials hold a request for a secret
-- that the operator must supply; the secret itself is never stored here.

CREATE TABLE IF NOT EXISTS notifications (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL DEFAULT 'info',
    title TEXT NOT NULL,
    body TEXT,
    -- The resource the notification points at, as JSON.
    subject TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'unread',
    read_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_notifications_state ON notifications(state, created_at);

CREATE TABLE IF NOT EXISTS notification_preferences (
    kind TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL DEFAULT 1,
    -- The delivery channel: inapp | webhook | none.
    channel TEXT NOT NULL DEFAULT 'inapp',
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS benchmark_results (
    id TEXT PRIMARY KEY,
    suite TEXT NOT NULL,
    -- The suite's score, 0..1.
    score REAL NOT NULL DEFAULT 0.0,
    -- The individual case results, as JSON.
    cases TEXT NOT NULL DEFAULT '[]',
    passed INTEGER NOT NULL DEFAULT 0,
    failed INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_benchmark_results_suite
    ON benchmark_results(suite, created_at);

CREATE TABLE IF NOT EXISTS credential_requests (
    id TEXT PRIMARY KEY,
    -- The provider the credential is for.
    provider TEXT NOT NULL,
    -- The credential name, e.g. `api_key`.
    name TEXT NOT NULL,
    reason TEXT,
    state TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_credential_requests_state
    ON credential_requests(state, created_at);
