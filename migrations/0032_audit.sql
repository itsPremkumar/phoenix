-- The durable audit stream.
--
-- A second, narrower view of the same world the run events describe: metadata only, with a
-- stable outcome vocabulary, readable across every run through a cursor. The table is
-- append-only: an audit record is never updated, because a record that can change is not an
-- audit record.
--
-- `source_id` and `source_sequence` make the append idempotent, so a replayed event is
-- stored once.
CREATE TABLE IF NOT EXISTS audit_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    at TEXT NOT NULL,
    kind TEXT NOT NULL,
    outcome TEXT NOT NULL,
    action TEXT NOT NULL,
    actor TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    agent_id TEXT,
    session_id TEXT,
    run_id TEXT,
    tool_name TEXT,
    tool_call_id TEXT,
    summary TEXT NOT NULL DEFAULT '',
    source_id TEXT NOT NULL,
    source_sequence INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_audit_events_source
    ON audit_events(source_id, source_sequence);
CREATE INDEX IF NOT EXISTS idx_audit_events_run ON audit_events(run_id);
CREATE INDEX IF NOT EXISTS idx_audit_events_kind ON audit_events(kind, seq);
CREATE INDEX IF NOT EXISTS idx_audit_events_at ON audit_events(at);
