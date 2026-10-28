-- Export the capability ledger for inspection or table-level recovery.
--
--   surreal sql --ns phoenix --db phoenix --pretty --file migrations\surreal\export_capability.sql
--
-- Restore by re-writing records through the adapter (CapabilityLedger::put), never by
-- a raw INSERT: a raw insert would bypass the version counter and the journal.
SELECT * FROM capability_record;
SELECT * FROM capability_event ORDER BY at ASC;