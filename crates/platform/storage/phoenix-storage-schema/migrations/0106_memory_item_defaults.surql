-- Phoenix schema migration: 0106_memory_item_defaults.surql
-- Replaces the boot-time `repair_memory_defaults` repair with a ledgered
-- migration. The statement only fills fields that are NONE: it never
-- overwrites an existing value and never deletes a row, so it is idempotent and
-- does not need the 0026-0029 attestation (that pattern exists for migrations
-- that merge or delete data). It is classified as a data backfill, so a
-- normal boot records it and leaves execution to the explicit release step
-- (`phoenix db migrate`, or PHOENIX_SCHEMA_DATA_BACKFILLS=1).
-- @phoenix-statement

    UPDATE memory_item SET pillar = pillar ?? 'experiential',
        category = category ?? 'knowledge',
        trust = trust ?? 0.5
    WHERE pillar IS NONE OR category IS NONE OR trust IS NONE;
