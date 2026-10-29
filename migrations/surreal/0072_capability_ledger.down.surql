-- 0072_capability_ledger (down)
--
-- Destroys capability records and their journals. Take a backup first:
--   phoenix backup --out <dir>      (or docs/CAPABILITY_LEDGER.md "Recovery")
--
-- Re-applying the up migration recreates empty tables; the data is not recoverable
-- from the schema alone, only from a backup or SurrealDB CHANGEFEED/backup history.

REMOVE TABLE IF EXISTS capability_doc_event;
REMOVE TABLE IF EXISTS capability_doc;