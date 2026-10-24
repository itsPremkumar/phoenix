# Cron persistence on SurrealDB

Phoenix cron API jobs are separate from the persisted `scheduled_job` task scheduler. The API stores the cron expression, timezone, prompt, delivery settings, next-fire projection, status counters, and execution history in the owner-scoped `cron_job` and `cron_job_run` tables.

## What this slice supports

- Owner-scoped create, list, read, patch, and delete for `/api/cron/jobs`.
- Owner-scoped due-job queries and run-history recording through `CronRepository`, for use by a future SurrealDB-backed dispatcher.
- Run history reads, job status, and the “run on next scheduler tick” request.
- Indexes for owner lookups, due jobs, and owner/job run-history queries.
- Deleting a job removes that owner's run-history records first.
- SQLite remains available through `StoreCronRepository` for the legacy local API. New SQLite API records carry the authenticated owner, and the adapter filters shared-table results by that owner.

The SurrealDB repository and API route use the same `SurrealRepositories` engine. The API integration test also checks the SQLite database remains empty when the Surreal repository is injected.

## Runtime boundary

This repository slice does **not** switch the cron dispatcher or its worker recovery path to SurrealDB. `AppState::scheduler` currently dispatches the separate scheduled-job abstraction, while the cron tick worker still depends on concrete `Store` cron operations. Therefore, SurrealDB cron CRUD and history are available when the API is explicitly injected with `CronRepository`, but cron dispatch is not yet a complete SurrealDB runtime path. Keep the global SurrealDB serve gate enabled until the worker consumes this repository and its cross-owner due-job policy, retries, and crash recovery are implemented and verified.

The `POST /api/cron/jobs/{job_id}/run` endpoint only recalculates and stores the next fire time, as its response says; it does not synchronously execute a job or create a run-history row. Preview parsing and timezone behavior remain in the shared `phoenix-cron` library, outside the database.

## Local verification

The targeted implementation coverage is in:

- `crates/phoenix-storage-surrealdb/tests/cron_repository.rs` for CRUD, due selection, run counters/history, deletion, and owner isolation.
- `crates/phoenix-api/tests/surreal_cron.rs` for API CRUD and the SurrealDB-versus-SQLite persistence boundary.

When no other Cargo build is holding the workspace lock, run:

```powershell
cargo test --offline -p phoenix-storage-surrealdb --test cron_repository
cargo test --offline -p phoenix-api --test surreal_cron
```
