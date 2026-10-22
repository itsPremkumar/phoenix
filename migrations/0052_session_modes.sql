-- Session posture and the cross-session messaging plane.
--
-- A thread is a conversation. This migration adds the two things a conversation needs to
-- take part in the wider runtime:
--
-- * a **mode** — the permission posture the session runs under, and the **name** other
--   sessions address it by. A forked session remembers where it came from.
-- * the **peer registry** and the **message plane** — how one session finds another
--   session and delivers a short note to it.

-- The session's permission mode: default | acceptEdits | plan | auto | dontAsk |
-- bypassPermissions.
--
-- The default is the conservative one, and a session that has never been configured runs
-- as if every gated call needed a decision.
ALTER TABLE threads ADD COLUMN mode TEXT NOT NULL DEFAULT 'default';

-- The name other sessions address this one by. NULL means the session is unnamed and
-- cannot be reached by a name.
ALTER TABLE threads ADD COLUMN session_name TEXT;

-- The thread this session was forked from, and the message the fork branched at.
ALTER TABLE threads ADD COLUMN forked_from TEXT;
ALTER TABLE threads ADD COLUMN forked_at_message_id TEXT;

CREATE INDEX IF NOT EXISTS idx_threads_session_name ON threads(session_name);
CREATE INDEX IF NOT EXISTS idx_threads_mode ON threads(mode);

-- The live sessions this runtime can reach.
--
-- A session appears here only when it binds its inbox, so the registry is a list of
-- reachable sessions rather than a list of sessions that once existed. A session that
-- has not been seen for a while is stale and is reaped.
CREATE TABLE IF NOT EXISTS session_peers (
    id TEXT PRIMARY KEY,
    -- The thread id of the peer session.
    session_id TEXT NOT NULL,
    -- The name peers address it by.
    name TEXT NOT NULL,
    -- The working directory the session runs in, so two same-named sessions can be told
    -- apart.
    working_directory TEXT,
    -- The machine the session runs on. The isolation boundary.
    machine_id TEXT NOT NULL DEFAULT '',
    -- The permission mode the session runs under.
    mode TEXT NOT NULL DEFAULT 'default',
    -- idle | busy | exited
    status TEXT NOT NULL DEFAULT 'idle',
    -- Whether the session has bound its inbox and can therefore be reached.
    inbox_bound INTEGER NOT NULL DEFAULT 0,
    last_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
-- A name addresses one session. Two sessions with the same name would make a message
-- ambiguous, so the name is unique.
CREATE UNIQUE INDEX IF NOT EXISTS idx_session_peers_name ON session_peers(name);
CREATE INDEX IF NOT EXISTS idx_session_peers_session ON session_peers(session_id);
CREATE INDEX IF NOT EXISTS idx_session_peers_seen ON session_peers(last_seen_at);

-- The messages that travel between sessions.
CREATE TABLE IF NOT EXISTS session_messages (
    id TEXT PRIMARY KEY,
    from_session_id TEXT NOT NULL,
    to_session_id TEXT NOT NULL,
    from_name TEXT NOT NULL,
    to_name TEXT NOT NULL,
    body TEXT NOT NULL,
    -- delivered | held | refused | expired | read
    status TEXT NOT NULL DEFAULT 'delivered',
    -- Why a held message is held, or why a message was refused.
    reason TEXT,
    -- The machine the sender is on. The isolation boundary.
    sender_machine TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    -- When a held message stops waiting for a human.
    expires_at TEXT,
    read_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_session_messages_inbox
    ON session_messages(to_session_id, status, created_at);
CREATE INDEX IF NOT EXISTS idx_session_messages_outbox
    ON session_messages(from_session_id, created_at);
