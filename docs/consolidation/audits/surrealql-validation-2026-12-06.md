# SurrealQL validation audit

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06. Scope: every checked-in `*.surql` file in the repository,
validated with the pinned SurrealDB 4.0.1 component CLI. Read-only: no
database was started, no file was changed, no migration was re-applied.

## Method

`surreal validate` (the CLI's offline parser) was run over the 34 migrations
under `crates/platform/storage/phoenix-storage-schema/migrations` and the 8
seed files under `seed/`, found with `rg --files -g '*.surql'`. No other
`*.surql` files exist in the tree (vendor and test fixtures are excluded by
the gate).

Result: 42 files, 40 valid, 2 invalid.

## The two legacy failures

| File | Parse error |
|---|---|
| `crates/platform/storage/phoenix-storage-schema/migrations/0001_base.surql` | ``Unexpected token `DEFINE`, expected the query to end`` (line 10) |
| `crates/platform/storage/phoenix-storage-schema/migrations/0027_audit_unification.surql` | ``Missing group idiom `owner_id` in statement selection`` (line 29) |

Both were written for an older parser and are still valid SurrealQL history
for the server version they were applied on. The 4.0.1 parser is stricter:
`0001_base.surql` has a `DEFINE ANALYZER` statement that needs a terminator,
and `0027_audit_unification.surql` groups by an idiom that the current parser
no longer accepts implicitly.

## Why they must not be edited

These migrations are **already applied** and **append-only**. The schema
ledger is checksum-verified, so editing an applied migration changes its
checksum and makes replay/verification fail (or silently diverges from every
database that already ran it). Fixing a historical file to please a newer
parser would be cosmetic and destructive. Any behavioral correction belongs
in a new, higher-numbered migration.

The gate therefore carries them in an explicit allowlist,
`powershell/qa/surrealql-validate-allowlist.json`, with a reason and the date
they were allowlisted. Any file not in that list must parse cleanly.

## Gate

```powershell
# Full gate (exit 0 = clean or known-legacy, exit 1 = new invalid file)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/qa-surrealql-validate.ps1

# Inspection mode: prints the table and exits 0
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/qa-surrealql-validate.ps1 -ReportOnly
```

`scripts/qa/qa-surrealql-validate.ps1` is the compatibility shim to the
canonical gate.

A new invalid file fails the gate and its CLI parse error is printed verbatim.
An allowlisted file that starts parsing again is reported as a stale entry to
prune, not a failure.

## Formatting follow-up

`@surrealdb/surql-fmt --check` is the natural formatting companion to this
parse gate. It is **not installed** in this repository and must not be added
as a dependency for this gate; validation is purely the pinned CLI's parser.
If a formatter is adopted later, it should be a separate gate so formatting
churn does not mask parse failures.
