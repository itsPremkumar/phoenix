-- Phoenix schema migration: 0125_proactive_dispatch_marker.surql
-- Records the board card an accepted proactive candidate was dispatched to,
-- so a restart can never dispatch the same candidate twice.
-- @phoenix-statement

DEFINE FIELD IF NOT EXISTS dispatched_card_id ON TABLE proactive_candidate TYPE option<string>;
