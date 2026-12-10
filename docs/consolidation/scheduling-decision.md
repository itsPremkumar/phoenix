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

Five parsers exist today (item 5 was undocumented in earlier revisions of this
decision); only the first is the canonical five-field grammar:

1. `CronSchedule` above — canonical, timezone-aware.
2. `phoenix-scheduler` `schedule::CronExpr` (UTC field lists, day-of-week
   0 = Sunday … 6 = Saturday, unrestricted when a full day list is present).
   R3.2 is implemented: it delegates parsing/next-fire computation to
   `CronSchedule` (`to_canonical`, `phoenix-scheduler/src/schedule.rs:69`) behind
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
4. The terminal heartbeat picker's classifier for `human_schedule` is a display
   classifier, not a next-fire computation; R3.3 is implemented — classification
   routes through `CronSchedule::parse`
   (`phoenix-agent-terminal-ui/src/heartbeats_picker/schedule.rs:111`, weekday
   translated at the boundary) instead of its own field-shape checks. The old
   `parse_cron_field` symbol no longer exists.
5. `phoenix-superagent` defines its own independent `CronSchedule`
   (`crates/plugins/proactive/phoenix-superagent/src/engine/cron_source.rs:52`):
   own `parse_field` (`:69-75`, weekday range 0-7 mapped `% 7`) and own
   `next_after` (`:96`). R3.2/R3.3 did not cover it; unlike the canonical engine
   it maps both 0 and 7 to Sunday.

## Time-zone source

The schedule's stored IANA name, parsed by `CronSchedule::parse`. UTC-only
legacy paths pass `"UTC"`.

## Catch-up policy owner

`phoenix-scheduler` `kernel::features::ClaimPolicy` / `CatchUpPolicy`:
canonical preset = catch-up ON, 120 s grace, batch 2; legacy-automations
preset = catch-up OFF, 3600 s grace, batch 32; control-plane preset = ON,
batch 100. R3.4 is implemented: the pure `decide()` test surface exists
(`phoenix-scheduler/src/dispatch_policy.rs:27`); preset values verified unchanged.

## Retry policy owner

`phoenix-scheduler` `kernel::retry` (claim retry/backoff), unchanged by the
cron delegation.
