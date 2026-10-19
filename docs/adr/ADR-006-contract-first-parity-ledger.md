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
