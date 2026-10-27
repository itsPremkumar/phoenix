CREATE TABLE IF NOT EXISTS expert_catalog (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    domain TEXT NOT NULL,
    strengths TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(strengths)),
    priority INTEGER NOT NULL DEFAULT 0 CHECK (priority BETWEEN 0 AND 255),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    ordinal INTEGER NOT NULL DEFAULT 0 CHECK (ordinal >= 0)
);
CREATE INDEX IF NOT EXISTS expert_catalog_order ON expert_catalog(ordinal, id);
CREATE TABLE IF NOT EXISTS expert_catalog_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    initialized INTEGER NOT NULL CHECK (initialized = 1)
);
