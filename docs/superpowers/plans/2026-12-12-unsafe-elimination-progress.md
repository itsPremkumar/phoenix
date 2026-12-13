# SDD ledger - plan: docs/superpowers/plans/2026-12-12-unsafe-elimination.md

Recreated 2026-12-13 after the environment cleaned the temp workspace. Full reports for
Tasks 2,3,4,6,7-12,14 were lost with it; results below are from the agents' returned
summaries and the git tree.

## Rulings
- Parallel dispatch authorized by the human partner; tasks grouped per file-owning agent.
- No worktree; unrelated user changes in the tree must be preserved.
- Register updates merged by the controller at the end; agents report notes instead.
- Agents do not run git; the controller commits.
- Task 3: if the Linux RSS measurement cannot run, delete uncalled cap_thread_arenas
  (dead code) but keep trim_freed_heap as one documented glibc FFI operation.
- External checkpoint process committed the whole tree as 5b9a7a71 ("HVJH",
  2026-12-13 06:47). Our edits are preserved in git; HEAD also moved with other work.
  Do not fight the external checkpointing; verify content, not status.
- Baseline at dispatch: 93 block/fn/impl + 3 unsafe extern = 96 literals, 9 crates,
  157 forbid roots, integrity ratchet exit 0.

## Task log
- Task 5: DONE_WITH_CONCERNS (agent A). tui-palette 1 -> 0, forbid added, rustix poll.
  82 tests pass on Windows; Unix-only poll test type-checked for Linux (exit 0), not executed.
  Concerns: disk pressure during build; a concurrently removed incremental dir;
  pre-existing clippy findings in phoenix-agent-types-incident.
- Task 6: (pending)
- Task 11: DONE_WITH_CONCERNS (agent C). security 5 -> 3 (prctl/setrlimit via nix).
  263 tests pass on Windows; Linux-target check + clippy exit 0. New Linux-only test
  type-checked, not executed here. Android cfg arm noted as pre-existing/unsatisfiable.
- Task 12: (pending)
- Task 3: DONE_WITH_CONCERNS (agent E). mallopt removed; malloc_trim kept per ruling.
  memory_release tests pass (2). Full-crate runs show failures (1 in agent-types,
  11 in terminal-ui) claimed unrelated - TRIAGE before final sign-off.
- Task 4: DONE (agent E). tests/cfg fixture no longer mutates env; phoenix-tui checks clean.
  qa/mirror-manifest.json now stale for that mirror entry (informational, out of scope).
- Task 13: DONE_WITH_CONCERNS (agent G). computer 21 -> 7 (xcap 0.10.1, enigo 0.6.1;
  audit re-run on resolved versions, pass). 16/16 tests before and after; clippy clean.
  SetForegroundWindow has no safe replacement. Parked: duplicate windows crate
  versions (warn-level), pre-existing rustfmt drift in computer.rs.
- Task 14: (pending)
- Tasks 2,7,8,9,10: (pending, agent F)
- Task 15: DONE (agent I). 14 tests pass on Windows; 1 new test; 16 literals unchanged.
  Parked: macos.rs imports `system_configuration` but the crate never declares it -
  pre-existing macOS build defect, needs its own ticket.

## Ground truth
- Unsafe recount after completed agents: see chat; final recount in Task 16.
