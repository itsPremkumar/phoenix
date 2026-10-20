-- The feedback ledger, the decision cache and the belief store.
--
-- The feedback ledger is the signal source for the self-evolution subsystem: it records
-- what the runtime did, what the user corrected and what the providers got wrong. The
-- ledger never decides anything on its own; it is evidence, and the promotion gate still
-- decides.
--
-- The decision cache is a ring of decisions the runtime already made. Only deterministic,
-- side-effect-free work may be cached, so the entry carries a fingerprint of the inputs
-- it depends on.
--
-- The belief store is the epistemic layer: what the agent holds to be true, how sure it
-- is and where the claim came from.
CREATE TABLE IF NOT EXISTS feedback_events (
    id TEXT PRIMARY KEY,
    -- tool_exec, user_correction, provider_error or self_heal.
    kind TEXT NOT NULL,
    -- The tool the event is about, when it is about one.
    tool TEXT,
    -- Whether a tool execution succeeded.
    success INTEGER,
    -- The class of the error: timeout, denied, not_found, rate_limit, provider_5xx, ...
    error_kind TEXT,
    -- The message, already redacted by the caller.
    message TEXT,
    run_id TEXT,
    thread_id TEXT,
    -- A stable digest of the context, used to dedupe repeated events.
    digest TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_feedback_kind_time ON feedback_events(kind, created_at);
CREATE INDEX IF NOT EXISTS idx_feedback_digest ON feedback_events(digest);

CREATE TABLE IF NOT EXISTS decision_cache (
    -- The hex SHA-256 of the canonical request.
    digest TEXT PRIMARY KEY,
    -- The tool the decision belongs to.
    tool TEXT NOT NULL,
    -- The canonical form of the arguments.
    canonical TEXT NOT NULL,
    -- The recorded output.
    output TEXT NOT NULL,
    -- Whether the recorded output was an error.
    is_error INTEGER NOT NULL DEFAULT 0,
    -- The tokens the original call cost, when it is known.
    saved_tokens INTEGER NOT NULL DEFAULT 0,
    recorded_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_decision_cache_tool ON decision_cache(tool);

CREATE TABLE IF NOT EXISTS beliefs (
    -- The key the belief is filed under.
    key TEXT PRIMARY KEY,
    -- What the belief says.
    value TEXT NOT NULL,
    -- verified, inferred, uncertain or contradicted.
    confidence TEXT NOT NULL,
    -- Who or what provided it.
    origin TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    last_verified TEXT NOT NULL,
    -- How many times the belief has been recalled.
    hits INTEGER NOT NULL DEFAULT 0,
    -- When the belief was last recalled.
    last_used TEXT,
    notes TEXT
);

CREATE INDEX IF NOT EXISTS idx_beliefs_confidence ON beliefs(confidence);
CREATE INDEX IF NOT EXISTS idx_beliefs_origin ON beliefs(origin);
