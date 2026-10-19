-- Identity: user accounts, browser sessions and personal access tokens.
--
-- A user is a human owner of resources. Passwords are stored only as Argon2id PHC strings.
-- Sessions and personal access tokens are stored only as keyed hashes, so a database leak does
-- not hand out usable credentials. The signing key lives in the existing `kv` table and is
-- created on first use, so the database must be treated as sensitive at rest.

CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL,
    -- Lowercased, trimmed email. Uniqueness is enforced here rather than on the display form.
    email_normalized TEXT NOT NULL UNIQUE,
    display_name TEXT,
    password_hash TEXT NOT NULL,
    -- Comma-separated role names, e.g. 'owner' or 'operator,viewer'.
    roles TEXT NOT NULL DEFAULT 'viewer',
    -- active | disabled
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_login_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_users_status ON users(status);

CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- Keyed hash of the session token. The token itself is never persisted.
    token_hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    user_agent TEXT,
    ip TEXT
);
CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_sessions_expires ON sessions(expires_at);

CREATE TABLE IF NOT EXISTS personal_access_tokens (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    -- Keyed hash of the token. The token itself is never persisted.
    token_hash TEXT NOT NULL UNIQUE,
    -- Comma-separated scope names. Empty means "inherit the owner's roles".
    scopes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT,
    last_used_at TEXT,
    revoked_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_pat_user ON personal_access_tokens(user_id);
CREATE INDEX IF NOT EXISTS idx_pat_revoked ON personal_access_tokens(revoked_at);
