# ADR-006: Contract-first, with a machine-checked route parity ledger

- Status: accepted
- Date: 2026-10-19
- Scope: the whole workspace, `scripts/alpha_route_parity.py`, `contracts/alpha-parity.md`

## Context

Alpha's backend exposes 962 HTTP routes. Phoenix exposed 62 route paths (75 method+path
pairs) when this decision was taken. "Parity" was previously a matter of prose in
`docs/FEATURE_PARITY_MATRIX.md`, which made it hard to say what was actually done and hard to
tell a renamed route from a missing one.

## Decision

Every domain is specified before it is implemented, and the specification is machine-checked.

- `contracts/alpha-parity.md` holds one row per Alpha route: method, path, tier, status and
  phase. It is the parity record of truth.
- `scripts/alpha_route_parity.py` boots Alpha's FastAPI application, walks its route table,
  reads Phoenix's registrations from the source, and reports the coverage delta. It can
  regenerate the ledger.
- Path parameters are normalised (`/a/{id}` and `/a/{thread_id}` compare equal) so a renamed
  parameter is not counted as a new route.
- A route enters the parity core only with an owner and a test plan. Everything else is
  Tier B by default.

## Consequences

- Coverage is a number, not an adjective: 962 Alpha routes, 89 Phoenix routes, 43 covered
  (4.5%) at the time of writing.
- A retired route carries a recorded reason. Nothing is dropped silently.
- The script needs Alpha's virtual environment to run, so it is a local and CI-on-demand tool
  rather than a build step.
- The tiering is a decision about *value*, not about difficulty: Tier C exists so that the
  port budget is spent on behaviour users can reach.

## Source snapshot (2026-10-28)

The checked-in ledger was refreshed from the current Phoenix Rust route registrations with:

```powershell
node scripts/alpha_frontend_gap.mjs --write-ledger
```

The source scan found 962 Alpha method/path pairs and 1,138 Phoenix method/path pairs;
330 Alpha pairs remain unregistered. The frontend-reference report found 68 pending
pairs, but that figure is only a lower-bound signal: the scanner recognizes literal
`/api/...` strings, while many frontend clients use relative paths which the shared HTTP
client prefixes with `/api`. A ledger row marked `registered` proves only that an Axum
method/path registration exists. It does not establish that the handler is wired to the
same feature, has equivalent authorization or response behavior, persists to SurrealDB,
or completes the lifecycle. The Alpha thread-scoped subagent-batch routes now have
matching Axum registrations and appear as registered in the ledger; their actual
SurrealDB-backed child-run behavior has not been compiled or tested. Phoenix persists
these batch documents and their journals in the owner-scoped SurrealDB capability ledger,
and runs a process-local worker after creation, control operations, and reads. A thread
batch-list read can restart work for pending records after a process restart, but there is
no global startup scan because the owner-bound ledger has no safe cross-owner enumeration
interface. This remains a partial port: Alpha submits native subagent batches from its
agent tool runtime, while Phoenix currently exposes an additional HTTP create endpoint
that dispatches ordinary Phoenix child runs. Result shape, execution semantics, worker
coordination across processes, and recovery therefore still need contract review and
runtime verification. A transaction-backed `put_and_append_event` operation has now
been added to the SurrealDB ledger and is used for subagent-batch transitions and
several enterprise lifecycle writes. It has not yet been compiled or exercised under
failure or concurrency, and existing capabilities that still call `put` then
`append_event` separately have not been migrated. The batch worker also uses fixed
concurrency and lease settings rather than Alpha's configurable capacity and lease
policy.
