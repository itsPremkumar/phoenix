-- The peer network: cross-installation identity, discovery, pairing and receipts.
--
-- Peers are other Phoenix installations. The tables record what two installations have
-- actually agreed on: the identities they have exchanged, the pairs they have formed
-- and the delivery receipts for what they have sent. Discovery announces where a peer
-- can be reached; it does not say it has been reached.

CREATE TABLE IF NOT EXISTS peer_identities (
    -- The peer's identifier: the fingerprint of its signing key.
    id TEXT PRIMARY KEY,
    -- A human-chosen name for that installation.
    name TEXT NOT NULL,
    -- The transport addresses the installation advertises.
    addresses TEXT NOT NULL DEFAULT '[]',
    -- Whether the transport is actually wired. Phoenix reports this honestly: until a
    -- real libp2p adapter is present, the transport is `unavailable`.
    transport_state TEXT NOT NULL DEFAULT 'unavailable',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_peer_identities_name
    ON peer_identities(name, created_at);

-- An invite: a secret a local installation produces for one peer to pair with. The
-- code is the payload a QR code renders.
CREATE TABLE IF NOT EXISTS peer_invites (
    id TEXT PRIMARY KEY,
    -- The code that is shared. It is not the secret hash: the code *is* the secret the
    -- peer needs, so its column is not hashed and the row is single-use.
    code TEXT NOT NULL UNIQUE,
    -- The name the invite carries for the peer to see.
    suggested_name TEXT NOT NULL DEFAULT '',
    -- open | accepted | expired
    state TEXT NOT NULL DEFAULT 'open',
    -- When the invite stops being acceptable.
    expires_at TEXT NOT NULL,
    created_by TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    accepted_by TEXT,
    accepted_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_peer_invites_state
    ON peer_invites(state, expires_at);

-- A pair: two installations that have exchanged identities and agreed to talk.
CREATE TABLE IF NOT EXISTS peer_pairings (
    -- The remote peer's identifier.
    peer_id TEXT PRIMARY KEY REFERENCES peer_identities(id) ON DELETE CASCADE,
    -- pending | paired | revoked
    state TEXT NOT NULL DEFAULT 'pending',
    -- The pairing's scope: what this peer may read.
    -- transcript | reports | full
    scope TEXT NOT NULL DEFAULT 'reports',
    -- Whether the peer is hidden from the operator's UI lists.
    hide_from_ui INTEGER NOT NULL DEFAULT 0,
    paired_at TEXT NOT NULL DEFAULT (datetime('now')),
    revoked_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_peer_pairings_state
    ON peer_pairings(state);

-- A delivery receipt for one message handed to one peer.
CREATE TABLE IF NOT EXISTS peer_receipts (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL,
    to_peer_id TEXT NOT NULL REFERENCES peer_pairings(peer_id) ON DELETE CASCADE,
    -- sent | delivered | read | failed
    state TEXT NOT NULL DEFAULT 'sent',
    -- What actually happened, when it failed.
    detail TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    UNIQUE (message_id, to_peer_id)
);

CREATE INDEX IF NOT EXISTS idx_peer_receipts_peer
    ON peer_receipts(to_peer_id, state, created_at);
