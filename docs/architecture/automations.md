# The automations subsystem

Phoenix can schedule work. An **automation** is a schedule, a payload and the state of its
last run; the whole thing persists in SQLite, so a schedule survives a restart.

This is the Rust counterpart of OpenClaw 2.0's "Automations" surface. The analysis, the gap
list and the deliberate omissions are in
[`../OPENCLAW_2_FEATURE_ANALYSIS.md`](../OPENCLAW_2_FEATURE_ANALYSIS.md).

## The pieces

| Piece | Where |
|---|---|
| The cron parser | `crates/compat/scheduling/phoenix-automations/src/cron.rs` |
| The schedule kinds | `crates/compat/scheduling/phoenix-automations/src/schedule.rs` |
| The job, payload, delivery and state | `crates/compat/scheduling/phoenix-automations/src/job.rs` |
| The decision layer | `crates/compat/scheduling/phoenix-automations/src/service.rs` |
| The persistence | `crates/phoenix-storage/src/automations.rs`, `migrations/0027_automations.sql` |
| The HTTP surface | `crates/hosts/phoenix-api/src/routes/automations.rs` |
| The runtime executor | `crates/hosts/phoenix-cli/src/automation_runtime.rs` |
| The scheduler loop | `crates/hosts/phoenix-cli/src/serve.rs` |
| The agent tool | `crates/plugins/tools/phoenix-tools/src/automations.rs` |

## Schedules

Three kinds, all evaluated in **UTC** (Phoenix ships no IANA time-zone database, and the CLI
says so):

* `at` — a one-shot RFC 3339 timestamp.
* `every` — a fixed interval measured from an anchor.
* `cron` — a 5- or 6-field expression.

The cron grammar is the classic one: `*`, a literal, `a-b`, `a,b,c`, `*/n`, `a-b/n` and `a/n`
(which means "from `a` to the field maximum, every `n`"). Month and day names are accepted.

Two day rules are implemented because they are the ones operators get wrong:

* **Vixie `OR`** — when *both* the day-of-month and the day-of-week field are restricted, a day
  matches when *either* field matches. `0 9 15 * 1` fires on the 15th **and** on every Monday.
* **The `+` modifier** — a `+` prefix on the day-of-week field switches to `AND` semantics.
  `0 9 15 * +1` fires only on Mondays that are also the 15th.

`L` in the day-of-month field means "the last day of the month".

## Payloads

| Payload | What it does | Model call |
|---|---|---|
| `system_event` | Enqueues a system message into the job's thread. | No |
| `agent_message` | A real turn through the shared `AgentRunner`. | Yes |
| `command` | An explicit argv, run through the `exec_command` **tool**. | No |

The `command` payload is deliberately *not* a second process-spawning path. It goes through
the tool registry, so the shell allowlist, the path jail, the process sandbox and the output
bounds all apply exactly as they do for a model-driven call. A scheduled command is never a
way around the policy.

## Session targets

| Target | Thread |
|---|---|
| `main` | The thread the job is bound to. |
| `isolated` | A thread derived from the job id: runs never contaminate each other, but the history still accumulates. |
| `custom` | A named thread that persists across runs. |

## Safety properties

* A job's tool allowlist can only narrow. The service never widens it.
* A job that fails **ten times in a row** is auto-disabled with the reason persisted, so a
  broken schedule cannot spin forever. A successful run resets the streak.
* A one-shot job removes itself **only after a successful run**. A failed one survives, so the
  failure can be inspected.
* A disabled job is never claimed.
* A job that cannot be scheduled is stored disabled with the reason recorded, rather than
  silently disappearing.
* A webhook delivery must be an `https://` URL.
* The due-job claim is one immediate SQLite transaction: the due jobs are selected and their
  `next_run_at` is cleared together, so a second scheduler cannot fire the same job.

## The scheduler

The scheduler lives in the Phoenix process (`phoenix serve`). It wakes every
`[automations] tick_seconds` (default 5), claims the jobs that are due, runs them and records
the outcome. The HTTP API and the scheduler share **one** `AutomationService`, so a job the
operator forces from the browser is recorded exactly like a job the scheduler fired.

The scheduler is what makes "Phoenix is running" part of the contract: a schedule only fires
while the process is alive. Every run is a row in `automation_runs`, so the history is
auditable after the fact.

## The surfaces

```bash
phoenix automations list [--all] [--json]
phoenix automations add --name "Morning brief" --cron "0 7 * * *" --message "Summarize the night"
phoenix automations add --name "Reminder" --at 20m --system-event "Check the drafts"
phoenix automations add --name "Probe" --every 15m --command scripts/check-queue.sh
phoenix automations show <id>
phoenix automations enable <id>
phoenix automations disable <id>
phoenix automations run <id>
phoenix automations runs <id>
phoenix automations remove <id>
```

`phoenix cron` is an alias for the whole command.

```
GET    /api/automations
POST   /api/automations
GET    /api/automations/{id}
PATCH  /api/automations/{id}
DELETE /api/automations/{id}
GET    /api/automations/{id}/runs
GET    /api/automations/runs
POST   /api/automations/{id}/run
POST   /api/automations/{id}/enable
POST   /api/automations/{id}/disable
```

The routes are owner-scoped like every other Phoenix resource: a user sees the automations it
owns, and the machine identity sees them all because it is the local operator's own
automation.

The agent can manage its own automations through the `automation_manage` tool, so a repeated
request can be promoted into a schedule. The tool goes through the same service, so the
bounds above apply to it too.

## What is not here

The OpenClaw 2.0 reference also has `on-exit` and `stream` schedules and a `script` payload.
All three need a supervised, long-lived process tree or a JavaScript code-mode executor that
outlives a single turn. Phoenix's execution model is spawn-and-kill per turn, so porting them
would mean a different runtime, not a feature. The omissions are recorded in
[`../OPENCLAW_2_FEATURE_ANALYSIS.md`](../OPENCLAW_2_FEATURE_ANALYSIS.md).
