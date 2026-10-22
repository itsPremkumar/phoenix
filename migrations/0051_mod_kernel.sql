-- The mod kernel: the ordered policy chain, the durable hold queue and the audit ledger.
--
-- The chain is ordered, and the order is the policy. The first rule that holds or
-- denies a command decides; the rules after it are still read and recorded, because a
-- reader of the ledger has to be able to see what the chain would have said.
--
-- A hold is durable because the thing it holds may be worth doing later: the call is
-- queued for a person rather than refused and forgotten. The ledger records every
-- decision, including the ones nobody had to act on, so that the chain's behaviour can
-- be read back rather than remembered.
CREATE TABLE IF NOT EXISTS mod_rules (
    id TEXT PRIMARY KEY,
    -- The name the rule is known by.
    name TEXT NOT NULL,
    -- The mod that contributed the rule.
    origin TEXT NOT NULL,
    -- The position in the chain. The chain is read in ascending position.
    position INTEGER NOT NULL,
    -- The command the rule matches. `*` matches every command; a trailing `*` matches
    -- every command that starts with the text before it.
    command_pattern TEXT NOT NULL,
    -- The text the arguments must contain, when the rule constrains the arguments.
    argument_contains TEXT,
    -- `hold`, `deny` or `note`.
    action TEXT NOT NULL,
    -- Why the rule acts. It is shown to whoever the action lands on.
    reason TEXT NOT NULL,
    -- Whether the rule is in the chain.
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_mod_rules_position
    ON mod_rules(position ASC, created_at ASC);

-- The durable hold queue.
CREATE TABLE IF NOT EXISTS mod_holds (
    id TEXT PRIMARY KEY,
    -- The command that was held.
    command TEXT NOT NULL,
    -- The arguments it was called with.
    arguments TEXT NOT NULL,
    -- The rule that held it.
    rule_id TEXT NOT NULL,
    -- Why it was held.
    reason TEXT NOT NULL,
    -- `held`, `released` or `approved`.
    state TEXT NOT NULL,
    created_at TEXT NOT NULL,
    resolved_at TEXT,
    resolved_by TEXT,
    note TEXT
);

CREATE INDEX IF NOT EXISTS idx_mod_holds_state
    ON mod_holds(state, created_at DESC);

-- The audit ledger. Every decision the chain made is written here.
CREATE TABLE IF NOT EXISTS mod_audit (
    id TEXT PRIMARY KEY,
    -- The command the decision was about.
    command TEXT NOT NULL,
    -- `allowed`, `held` or `denied`.
    decision TEXT NOT NULL,
    -- The rule that decided, when a rule decided.
    rule_id TEXT,
    -- The reason the decision was made.
    reason TEXT NOT NULL,
    -- Who or what made the decision.
    actor TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_mod_audit_created
    ON mod_audit(created_at DESC);
