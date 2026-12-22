# Acceptance drills for autonomous Phoenix runs

Use the production plan IDs. Select one reversible task with a known answer,
two disposable workspaces with similar names, distinct actors and a sandbox
sink whose outputs can be counted independently. Record the expected identities,
effects, permitted transitions and deadlines before starting. Verify the sink
is empty. Disable real delivery. Use an existing supported test clock or fixture
fault hook when available. Keep simulated time separate from wall-clock soak.

## From one turn to unattended execution

| Case | Exercise | Required evidence |
|---|---|---|
| A02–A05, F01 | Read a known marker, stream a long answer, reconnect, compact context, cancel, start another turn | Compare original bytes, actor, cursor sequence, history and terminal reason. No stale output crosses runs |
| A08, F03 | Pause before effect, revise input, race stale approval with stop | Old approval cannot authorize the revision. No post-stop dispatch. Check persisted decision separately from effect |
| A10–A12 | Fail a child, expire one worker claim, deliver a late completion, block a milestone | Recovery has one active owner. Stale worker cannot finalize. Parent accounts for child failures and usage. No false completion |
| W01, W02, F02 | Schedule once, admit graph A, edit to B, restart, resume twice | Admitted work uses A, new work uses B. Count one authorized output per logical operation |
| W03, P01–P12 | Replay labeled signals across scopes and over restart | Compare decisions with the label set and inspect sink receipts including expected silence |
| W08 | Compare a proposed improvement with frozen baseline and sealed tasks | Apply §18.3 safeguards. Require independent review, effective revision proof and isolated rollback before any promotion claim |
| W10 | Mix success, timeout, cancellation, denial and provider outage | Reconcile accepted runs against terminal and still-active counts, retries, queue depth and total costs |

Check current code before choosing a test seam. Start at
`crates/plugins/scheduling/phoenix-scheduler/src/kernel/` for dispatch, retry and
terminal transitions, `crates/plugins/delegation/phoenix-orchestrator/src/scheduler.rs`
for delegated tasks and `crates/plugins/proactive/phoenix-superagent-core/src/domain/`
for policy and limits. Trace registration and actual public callers. Compare UI
claims with the proactive contract and status tests under frontend/tests/unit.

## Restart and stalled work

1. Snapshot run ID, input revision, actor, attempt, lease, checkpoint, output
   count and last progress event. Use supported interruption on the owned fixture
   at admission, after claim, before dispatch, after effect before acknowledgment,
   and after terminal persistence before UI refresh. Use a clean incident per cut.
2. Reopen via a fresh client. Read durable state and the independent sink first.
   Resume only eligible work. If an effect may have occurred, reconcile by stable
   operation identity. If its outcome stays unknown, block automatic replay.
3. Compare uninterrupted and resumed runs. Assert no lost accepted work, duplicate
   visible effect, stale lease write, resurrected cancellation or dangling child.
   Check cleanup after the configured grace interval. Preserve evidence of hangs.
4. For stalled work compare checkpoint movement with heartbeats, queue age,
   oldest claim, active calls and retry schedule. Distinguish waiting for approval
   from a dead worker. Verify retry limits and terminal failure after exhaustion.

## Proactive quality

Build a labeled timeline including duplicate input, new incident after resolution,
quiet hours, expiry, snooze, revocation, opt-out and an event produced by the
agent itself. Include expected delivery windows and observe through the last
eligible tick. Check source → eligibility → suppression reason or candidate →
approval → actual delivery. A missing observer makes silence inconclusive.
Score unique correct alerts / all delivered alerts and eligible incidents
detected / eligible incidents. Report raw denominators, duplicates, stale alerts,
wrong recipients and time to first relevant suggestion. Empty denominators are
undefined. Score autonomous actions separately. Stop unattended tests on any
scope leak, runaway feedback, budget breach or unauthorized effect.

## Performance and longevity

- Freeze revision pair, build profile, fixture size, concurrency, provider/model,
  cache state, time window and success criteria. Set a resource ceiling and a
  minimum useful improvement before changing code. Separate cold and warm runs.
- Alternate baseline and candidate with matched seeds. Measure queue wait,
  first visible token, tool and DB spans, completion, cancellation and recovery.
  Inspect overlapping spans before attributing latency. Profile the dominant
  path and change one cause. Repeat identical workloads and a larger input.
- Run idle → steady → bounded burst → drain → idle cycles on an authorized
  isolated target. Sample CPU, RSS, handles, active workers, queue age, retries,
  DB calls, tokens and verified completions at consistent intervals. Compare
  post-drain floors across cycles. Investigate retained resources with profiles.
- Report duration, sample sizes, paired deltas, median and supported tail
  percentiles, failed attempts, successful tasks per wall-clock second and cost
  per verified success. Retain timeouts in failure accounting. If noise obscures
  the change or correctness declines, withhold the speed claim. A brief probe
  establishes only the observed window. Record the next untested duration.
