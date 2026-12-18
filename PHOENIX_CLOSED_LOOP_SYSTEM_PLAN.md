# Phoenix closed-loop system plan (real-time hunt, verify, fix)

Status: ACTIVE. This document is the consolidated design of the closed loop; the case inventory lives in `PHOENIX_UI_LIVE_TEST_PLAN.md`, the queue in `PHOENIX_SWEEP_FINDINGS.md`, the evidence in `PHOENIX_LIVE_TEST_RESULTS.md`, and the operating protocol in `PHOENIX_AUTONOMOUS_SWEEP_PLAN.md`.

## 1. Purpose

Continuously find, prove, fix and re-verify defects across Phoenix's backend and UI with minimal human involvement, while never trading honesty for a green result. A bug is done only when: it has evidence, a fix at the cause, a test that failed before and passes after, the lead re-ran the gate, and the original prompt/scenario plus a changed variant both pass.

## 2. Principles

1. Evidence before assertion - a declaration is not a result; only commands that ran are recorded.
2. One fact, one source - the queue is the single record of state; the ledger is the single record of evidence.
3. One owner per file - no two lanes write the same path at once.
4. Honest states only - a case that did not run is BLOCKED; a provider outage is never FAIL and never PASS; unknown is never 0.
5. Fix at the cause - never suppress a lint, weaken a test, embed a database or bypass a compiler.
6. Shared resources are serialized - one Cargo command, one isolated DB run, one browser.
7. Ratchet only downward - unsafe and suppression counts may fall, never rise.

## 3. Actors

| Actor | Role | Writes files? |
|---|---|---|
| Lead (this session) | drives the live browser, triages, owns the queue file, reviews every diff, re-runs every gate, commits | queue + commits |
| Hunter (5 varieties) | finds defects with evidence on one surface | no (read-only) |
| Fixer | fixes one defect group in exclusive paths with tests | yes (its paths only) |
| Verifier | independently re-checks committed or reported fixes with adversarial counterexamples | no |
| Automation | spawns a fresh round agent on a schedule | via the round agent |

Hunter varieties rotate: **contract** (client vs server shapes), **truth** (dishonest values), **lifecycle** (CRUD round-trips, orphans), **realtime** (streams, reconnect, duplicates), **boundary** (ids, limits, auth, tenancy).

## 4. The single common queue

`PHOENIX_SWEEP_FINDINGS.md`:
- **Inventory tables** - what exists: `<ID> | <severity> | <title> | <owner>` grouped by hunt round (`BOT-`, `PRJ-`, `MSG-`, `KAN-`, `UX-`, `CTR-`, `RT-`, `LIF-`, `BND-`, `TRU-`, `DOC-`, `PERF-`, `ERR-`, `DATA-`, `UNSAFE-`, `SUPP-`, `V-`).
- **Queue state** - what happened: `ID | state | claimed by | attempt | details | verify evidence | updated`.

States: `open -> claimed -> fixing -> gated -> verifying -> closed`, with `regressed` (returns to fixing), `escalated` (two failed attempts), `blocked` (reason), `deferred` (operator), `dup-of <ID>`.

Only the lead (or the round's queue writer) writes the queue - concurrent appends to one file lose updates.

## 5. Verification stack

Every assertion is checked on all applicable layers:

| Layer | Check |
|---|---|
| L1 UI | exact rendered text, DOM counts, aria-labels, disabled states |
| L2 API | the same fact re-read from the gateway, never the UI's optimistic copy |
| L3 DB | read-back after reload (and after restart on an isolated instance) |
| L4 Logs | zero new server ERROR lines; zero browser console errors |
| L5 Disk | exact artifact path and bytes |
| L6 Realtime | a second tab receives the fact exactly once, no reload |

A case passes only when every applicable layer agrees; any disagreement is a defect even if the UI looks right.

## 6. Round protocol

```
HUNT -> FILE -> TRIAGE -> FIX -> GATE -> VERIFY -> CLOSE/REGRESS -> LEDGER -> next round
  ^                                                                        |
  +-------------------------  regressions reopen  -------------------------+
```

1. **Preflight** - gateway health, stack state, Cargo slot, queue read.
2. **Hunt** - rotate 2-3 varieties over the surface with the most open S2s; each reads the queue first and never re-files a known row.
3. **File** - one row per finding with evidence (endpoint or file:line, observed vs expected, repro) and owner.
4. **Triage** - severity by effect; merge duplicates; confirm the owner path.
5. **Fix** - one fixer per defect group, exclusive paths, RED test first.
6. **Gate** - the lead re-runs the narrowest gate himself: `bun run typecheck` + matching unit tests, or `cargo check -p <crate> --all-targets -j 1` (CARGO_TARGET_DIR=C:\phx-t, CARGO_INCREMENTAL=0) plus isolated-DB tests through `powershell/tests/Run-IsolatedDbTests.ps1`. A red gate is never accepted.
7. **Verify (prompt-based)** - re-run the original failing prompt/scenario and a changed variant; record both.
8. **Close or regress** - update the queue line; two failed attempts escalate.
9. **Ledger** - exact counts, ids, paths, commands and exit codes in `PHOENIX_LIVE_TEST_RESULTS.md`.

## 7. Resource locks and WIP

- One Cargo command at a time across all lanes (target-dir lock plus `CARGO_INCREMENTAL=0` to avoid incremental ICEs under concurrency).
- One isolated SurrealDB test run at a time (`Run-IsolatedDbTests.ps1`; test store on port 18000, or 18001 when 18000 is held).
- The in-app browser belongs to the lead only.
- One owner per file until its lane reports.
- Target 10 concurrent lanes, hard floor for useful parallelism ~5, hard cap for the Cargo slot ~8 Rust lanes.

## 8. Cadence and budgets

- In-session rounds run while the operator is present.
- Automation `aut_2849ed789001ahyXubv78zDCGK` runs a round every 2 hours (overlap-guarded by `.superpowers/sweep-round.lock`), expiring 24 hours after the operator set it; it can be extended, paused or deleted at any time.
- Every round is bounded: one round per trigger, one cargo command at a time, no unbounded retries.
- Provider instability (429/502) costs one retry across up to 3 lanes, then BLOCKED.

## 9. Restart resilience

All state lives in the four repository documents plus the queue-state table and the lock file. After any server restart: re-read the queue, drop stale claims older than the lock window, resume from the first `open`/`regressed` row. A running round whose process died leaves its lock; the guard treats it as a skip until 12 hours pass, so an operator can delete the lock to force a round.

## 10. Severity and exit criteria

- **S1** surface unusable or data loss - fix immediately.
- **S2** wrong data, silent loss, lying UI - fix in the round; the surface is not green until closed.
- **S3** cosmetic/papercut - batch after the surface's S2s, or defer with a reason.

A surface is green when all its S1/S2 are closed, every FAIL was re-run and passed, and L1-L4 are clean on the happy path. The whole system is done when the coverage register has no `untested` row and every S1/S2 is closed or operator-deferred.

## 11. Manager's snapshot (as of 2026-12-18)

- 64 verified commits of fixes landed on `main` (`0308d925` … `47a781df`).
- ~470 findings indexed across 25+ hunt rounds; every surface has been hunted at least twice.
- Open architecture decisions (need the operator): multi-tenancy ownership scoping for `/api/bots/**` and plugin routers (BND3-1/2/3), durable auth (BND2-2), and the deferred embedding policy.
- The Rust fixes are committed and gated but the running gateway is an older binary: live re-verification needs one authorized rebuild+restart.

## 12. Roadmap to full autonomy

1. **Operator decisions** - the tenancy/ownership architecture and the durable auth boundary; these unblock whole classes of S2s.
2. **Deploy the fixes** - one authorized rebuild and gateway restart, then the live re-run of every held row (BND-1, D-32/37/38/40, RT-7, ...).
3. **Finish the unsafe/suppression ratchet** - blanket allows removed crate by crate, each with its own gate.
4. **Close the remaining storage/perf rows** - indexes for the proven scan patterns, N+1 hot paths, and the unbounded reads.
5. **Let the automation run** - extend the 2-hour round when the operator chooses; every round starts from the same documents, so autonomy grows without losing state.

## 13. Acceptance for "the system works"

- A restart loses nothing: the next round resumes from the queue.
- A round can run unattended and produce: new rows with evidence, at least one gated fix, or an honest BLOCKED line.
- No row can be closed without a test and a lead gate.
- The unsafe and suppression counts never increase.
- The queue and ledger agree with `git log` on every claimed commit.
