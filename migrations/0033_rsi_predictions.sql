-- The predictive RSI service's record: one forecast and the outcome that followed it.
--
-- A forecast that is never checked against an outcome is a guess with a decimal point, so
-- every forecast is written down and resolved when the run it was about finishes.
CREATE TABLE IF NOT EXISTS rsi_predictions (
    id TEXT PRIMARY KEY,
    predicted REAL NOT NULL,
    outcome INTEGER,
    run_id TEXT,
    created_at TEXT NOT NULL,
    resolved_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_rsi_predictions_created ON rsi_predictions(created_at);
