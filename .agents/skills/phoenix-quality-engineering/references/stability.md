# Phoenix crash prevention and recovery plan

Use this plan with the repair loop in SKILL.md. Run the read-only inventory with
`--stability` for the ordered drills plus their original acceptance checks.
Attach results to existing IDs. Apply the same failure modes to other enabled
features discovered in the full inventory. Follow production plan §§14 and 21–23.

## 1. Establish what must survive

Record the candidate digest, SHA and local diff, OS, client, build profile,
fixture, worker limits, seed, expected effects and known failures. Separate
debug, packaged and real-provider evidence. Verify the process tree and service
ownership. Use synthetic accounts and isolated fixtures only. Never interrupt
an operator service, fill the host disk or exhaust host memory.

Set the observation window, load ceiling, recovery deadline, maximum queue age,
shutdown grace, memory and handle limits from typed settings and agreed objectives.
Where an objective is missing, report measurements and leave that verdict open.
Start with one successful turn, denial, cancellation, clean shutdown and fresh
start. Capture idle, active and drained resource baselines before injecting faults.

## 2. Reproduce and contain

Distinguish process exit, lost task, frozen UI, slow readiness, deadlock,
starvation and dependency outage. Observe client progress independently of
health probes. For an unplanned incident pause new test admissions, preserve
the failure and reconcile any in-flight effect before retrying.

- **Exit or panic** — capture process role, parent and child identity, exit
  code or signal, build identity, last transition, sanitized stack frames,
  resource pressure and supervisor restart history. Keep raw dumps private.
- **Hang** — sample progress twice across the expected transition deadline.
  Compare heartbeat, last checkpoint, oldest queued work, waits, CPU, active
  calls and pending approvals. Preserve evidence before any controlled recovery.
- **Growth** — compare post-drain memory, handles, sockets, tasks, subscriptions,
  leases and child processes across matched cycles. Trace retained owners.
  Distinguish cache warmup from sustained growth.
- **State loss** — compare admitted IDs with terminal, active and unresolved
  records from a fresh observer. Compare sink receipts independently. Mark
  unknown effects pending reconciliation and prevent duplicate dispatch.

Trace the first divergence through the owning code. Inspect supervisor.rs,
backoff.rs and recovery.rs in crates/hosts/phoenix-supervisor/src for lifecycle
issues. Check the relevant plugin for failed work. For interrupted root and
child turns follow tracker N-03 and verify the actual gateway resume route.
Check test discovery in current manifests before trusting historical counts.

## 3. Exercise failure boundaries

Use supported fault hooks, constrained disposable fixtures and owned child
processes only. Record deliberate interruptions separately from unexpected exits.
Repeat each scenario after removing the fault and submit a new independent task.

| Case | Inject or observe | Required outcome |
|---|---|---|
| A01 | Slow dependency startup, unavailable store, invalid fixture configuration | Readiness is honest. No premature restart during valid startup. Persistent failure exhausts the configured restart budget with actionable diagnostics |
| F19 | Repeated child exit, unrelated listener, tray exit during startup | Backoff and crash-loop protection work. No duplicate gateway, orphan child or termination of another owner's service |
| A02 | Empty, malformed, Unicode and boundary-size input | Valid input completes. Invalid input returns a bounded typed error without terminating the session |
| A03 | Disconnect mid-stream, reconnect twice, reload UI | One ordered history, no duplicate terminal event, responsive controls |
| F04 | Slow subscriber, stale cursor, interrupted checkpoint | Authorized refetch or replay restores state without repeated effects or unbounded buffering |
| A04 | Stop during provider wait, tool call and shutdown | Cancellation drains owned work within grace. No late writes or surviving children |
| A05 | Long context crossing compaction and repeated turns | Required constraints survive and resource use stays bounded |
| A06 | Provider timeout, malformed response and unavailable fallback | Bounded retry, accurate attribution and visible terminal failure when exhausted |
| A09 | Optional plugin fails startup or exits mid-call | Failure stays visible and isolated. Independent capabilities remain usable |
| T06 | Disconnect integration and revoke grant during reconnect | No retry under stale authority and no leaked connection |
| F03 | Approval persistence failure racing stop | No premature completion or unauthorized effect |
| A11 | Expired worker lease followed by late completion | One current owner and no stale commit |
| A12 | Unreachable goal and repeated identical failure | Bounded attempts, truthful incomplete status and working stop control |
| W01 | Restart near scheduled fire and cancel pending work | Compare actual deliveries with authorized occurrences. No duplicates |
| W02 | Interrupt before effect and after effect before acknowledgment | Resume only eligible work. Reconcile ambiguous receipts before retry |
| P04 | Fail a proactive tick then restore dependency | Visible bounded recovery and one scoped result |
| P12 | Notification produces another monitored event | No self-trigger storm or unbounded queue |
| W09 | Repeated client open, close, suspend and reconnect | No frozen view, leaked listener or stale session. Other clients remain usable |
| W10 | Burst then drain, simulated quota or write failure | Backpressure and actionable errors. No false success or silent lost work |
| W11 | Restore a known backup into a disposable clone and reject a damaged copy | Verify hashes, permissions, fresh read and approved write without touching operator data |

## 4. Repair and prove durability

Reduce each incident to a failing test before patching. Inspect unchecked input,
unobserved task exits, locks across waits, blocking calls, unbounded queues,
retry multiplication and missing cancellation or cleanup. Fix the evidenced
cause at its owner. Avoid panic wrappers, blind restarts and longer timeouts.
Run focused regression, changed input, neighboring failure cases and repository
gates. Repeat against the rebuilt candidate through the original client.

Progress from isolated faults to mixed workloads, then the integrated R01–R06
journey and an authorized wall-clock soak. Use the load cycles and metrics in
[automation.md](automation.md). Exercise scheduled boundaries, idle recovery,
repeated restart, reconnect and shutdown under load. Stop escalation on data
loss, an unexpected crash, runaway consumption, a breached safety limit or
an unresolved effect. Preserve the incident and continue safe independent work.

## 5. Decide and checkpoint

Require zero unexpected exits, panics, hangs, lost accepted tasks, duplicated
effects, leaked workers and unresolved safety failures in the observed window.
Require bounded retries, resource recovery after drain, expected failure
containment, successful fresh work and recovery within declared objectives.
Record failures even if a later retry succeeds. A watchdog restart cannot
convert a failed run into a pass.

Report per profile and case the tested duration, attempts, concurrent load,
unexpected exits, injected faults, recoveries, recovery time, peak and drained
resources, outstanding effects, exact gate results and evidence links. Separate
service readiness from task recovery. Mark interrupted soaks and missing
observations incomplete. Retain the last safe checkpoint, next drill and
remaining duration. Limit stability claims to the exact build and workload tested.
