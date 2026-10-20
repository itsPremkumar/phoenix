-- The messaging channels.
--
-- A channel is a way for a person to reach the agent when they are not in the browser.
-- Three tables carry it:
--
-- * `channel_bindings` maps a chat to a Phoenix thread, so a conversation continues across
--   restarts and a channel message becomes a turn in the same thread the browser shows.
-- * `channel_messages` is the transcript of what arrived and what was sent, so the
--   conversation is auditable from one place.
-- * `channel_outbox` is the delivery queue. A message that could not be delivered is
--   retried with backoff and, if it still cannot, it stays visible instead of being
--   dropped silently.
--
-- The bindings carry the owning principal, so channel traffic obeys the same RBAC as
-- the HTTP API: a chat that maps to a principal with no role gets no work done.
CREATE TABLE IF NOT EXISTS channel_bindings (
    -- The channel id, for example `telegram`.
    channel TEXT NOT NULL,
    -- The chat the binding is for.
    chat_id TEXT NOT NULL,
    -- The Phoenix thread the conversation lives in.
    thread_id TEXT NOT NULL,
    -- The principal the chat belongs to.
    principal_id TEXT,
    -- The owning account, for the ownership guard.
    owner_id TEXT,
    -- A human-readable label.
    label TEXT,
    -- Whether the chat is still active.
    active INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (channel, chat_id)
);

CREATE INDEX IF NOT EXISTS idx_channel_bindings_thread ON channel_bindings(thread_id);

CREATE TABLE IF NOT EXISTS channel_messages (
    id TEXT PRIMARY KEY,
    channel TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    -- `inbound` or `outbound`.
    direction TEXT NOT NULL,
    thread_id TEXT,
    run_id TEXT,
    -- The provider's own message id, when there is one.
    message_id TEXT,
    -- The text body.
    body TEXT,
    -- The kind of media, when the message carried any.
    media_kind TEXT,
    -- A reference to the media, never the media itself.
    media_ref TEXT,
    -- queued, sent, delivered or failed.
    status TEXT NOT NULL,
    error TEXT,
    -- The key that makes a retry idempotent.
    idempotency_key TEXT,
    created_at TEXT NOT NULL,
    sent_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_channel_messages_chat ON channel_messages(channel, chat_id, created_at);
CREATE UNIQUE INDEX IF NOT EXISTS idx_channel_messages_idempotency
    ON channel_messages(idempotency_key) WHERE idempotency_key IS NOT NULL;

CREATE TABLE IF NOT EXISTS channel_outbox (
    id TEXT PRIMARY KEY,
    channel TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    -- The serialized outbound message.
    payload TEXT NOT NULL,
    -- How many delivery attempts have been made.
    attempts INTEGER NOT NULL DEFAULT 0,
    -- When the next attempt is due.
    next_attempt_at TEXT,
    -- queued, sending, sent or failed.
    status TEXT NOT NULL DEFAULT 'queued',
    error TEXT,
    -- The key that makes a retry idempotent.
    idempotency_key TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_channel_outbox_due ON channel_outbox(status, next_attempt_at);
CREATE UNIQUE INDEX IF NOT EXISTS idx_channel_outbox_idempotency
    ON channel_outbox(idempotency_key) WHERE idempotency_key IS NOT NULL;
