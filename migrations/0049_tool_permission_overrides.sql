-- The per-user capability overrides.
--
-- The gate matrix says what a capability requires at each origin. An override says
-- what *this user* is allowed to do with it, and it can only ever narrow: a user may
-- forbid a capability for themselves, or permit one the operator has already allowed.
-- Nothing here can widen the operator's policy, because a row that tried to would be
-- rejected when it was written rather than when it was read.
--
-- The row is keyed by (owner, capability) so there is exactly one override per pair,
-- and a second write replaces the first rather than accumulating a list whose winner
-- depends on the iteration order.
CREATE TABLE IF NOT EXISTS tool_permission_overrides (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL,
    capability TEXT NOT NULL,
    -- The requirement the user installs: ungated, gated_unless_granted, forbidden,
    -- ask or allow. The value is checked when it is written, so an unrecognised word
    -- is a configuration error rather than a silent fallback.
    requirement TEXT NOT NULL,
    -- The exact call the override covers, when it covers one.
    fingerprint TEXT,
    -- When the override was made.
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_tool_permission_overrides_owner_capability
    ON tool_permission_overrides(owner_id, capability);
CREATE INDEX IF NOT EXISTS idx_tool_permission_overrides_owner
    ON tool_permission_overrides(owner_id);
