# Scheduling consolidation decision

Recorded 2026-12-05 (remaining-consolidation R3.1; duplication plan Phase 2).

## Canonical cron engine

`phoenix_scheduler_cron::CronSchedule` (`crates/plugins/scheduling/phoenix-scheduler-cron`)
is the only canonical five-field cron engine: IANA time zones via `chrono-tz`,
5-year lookahead, typed `CronError`, no macros (`@daily` is rejected), and
day-of-week numbering **1 = Sunday … 7 = Saturday** (0 is rejected, never
aliased). Next-fire behaviour is pinned by
`golden_next_fire_cases_across_timezones_and_calendar_edges` in that crate
(UTC, Asia/Kolkata fixed +05:30, America/New_York spring gap and fall-back
overlap, Feb 29, day-of-week 1 and 7, unsatisfiable expressions).

## Grammar boundaries that stay separate (no feature deletion)

Three parsers exist today; only the first is the canonical five-field grammar:

1. `CronSchedule` above — canonical, timezone-aware.
2. `phoenix-scheduler` `schedule::CronExpr` (UTC field lists, day-of-week
   0 = Sunday … 6 = Saturday, unrestricted when a full day list is present).
   R3.2 delegates its parsing/next-fire computation to `CronSchedule` behind
   the unchanged `Schedule` API, translating day-of-week numbers at the
   boundary (+1 into canonical, −1 back) so stored expressions keep their
   meaning. Direct delegation without translation would silently move
   `0 9 * * 1` from Monday to Sunday.
3. `phoenix-scheduler` automations `CronExpr` — a superset grammar (optional
   seconds field, `L` last-day-of-month, `+` AND day semantics, previous-
   occurrence lookup, 0 and 7 both Sunday). The canonical engine cannot
   express these, so this parser is **not** delegated; it remains the
   automations grammar and is documented here as a deliberate boundary,
   not leftover duplication.
4. The terminal heartbeat picker's `parse_cron_field` is a display
   classifier for `human_schedule`, not a next-fire computation; R3.3 routes
   its classification through `CronSchedule` parsing instead of its own
   field-shape checks.

## Time-zone source

The schedule's stored IANA name, parsed by `CronSchedule::parse`. UTC-only
legacy paths pass `"UTC"`.

## Catch-up policy owner

`phoenix-scheduler` `kernel::features::ClaimPolicy` / `CatchUpPolicy`:
canonical preset = catch-up ON, 120 s grace, batch 2; legacy-automations
preset = catch-up OFF, 3600 s grace, batch 32; control-plane preset = ON,
batch 100. R3.4 extracts the pure `decide()` test surface over these
presets; it must not change their values.

## Retry policy owner

`phoenix-scheduler` `kernel::retry` (claim retry/backoff), unchanged by the
cron delegation.
