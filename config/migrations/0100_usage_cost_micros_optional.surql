-- Phoenix schema migration: 0100_usage_cost_micros_optional.surql
-- 0004_core.surql defines `usage_record.cost_micros` as `number DEFAULT 0`.
-- Under SCHEMAFULL, a repository write of NONE (an unpriced provider call)
-- is silently coerced to a measured 0, so usage_totals can no longer tell
-- "free" from "unknown" even though the code counts `cost_micros IS NONE`.
-- Redefine the field as option<number> with no DEFAULT so NONE stays NONE.
-- No data group is rewritten: existing rows keep their stored values, and a
-- persisted 0 may be a legitimate free call, so it must not be guessed as
-- unknown. New unpriced writes are the ones that stop being mis-measured.
-- @phoenix-statement

    DEFINE FIELD OVERWRITE cost_micros ON TABLE usage_record TYPE option<number>;
