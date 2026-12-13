# Automations

## What runs in the background

Phoenix can act without an active chat turn:

| System | What it does | Approval |
|---|---|---|
| Scheduler | Durable scheduled jobs, at-most-once dispatch, cron with IANA time zones | Per job/tool policy |
| Automations engine | Event/condition-driven automation definitions | Approval-gated actions |
| Proactive engine | Signals → judgment → watch rules → briefs → cards | Actions are approval-gated; a kill switch demotes Act to Ask |
| Superagent | Autopilot with cost ledger and decision reuse | First-class approval stage |
| Goal autopilot | Decomposes and executes goals via swarms and the scheduler | Tool approvals still apply |
| Ticket/subagent workers | Claim durable tasks and run turns | See the approval caveat below |

All of these run inside the always-on supervised service.

## CLI

```powershell
phoenix automations list        # alias: phoenix cron
phoenix automations --help      # 8 subcommands in the current CLI
phoenix jobs --help             # 7 subcommands
phoenix queue --help
phoenix watch --help
```

The API exposes scheduled-task, cron, automation and workflow families
(`/api/scheduled-tasks`, `/api/cron`, `/api/automations`, `/api/workflows`).

## Cron

Cron expressions are parsed by the canonical `phoenix-scheduler-cron` engine
with IANA time zones. Example expressions (`* * * * *` = every minute) follow
standard five-field cron syntax; use the CLI help for the exact accepted form.

## Approval model

- The proactive engine proposes; you approve.
- Tool-level approvals apply to any background turn.
- The e-stop stops agent activity.

**Known caveat:** the proactive ticket worker calls `execute_turn` without a
task link and has no `ApprovalRequired` parking branch, so a gated tool would
fail the worker instead of parking for approval. Prefer paths that park
approvals (interactive turns, superagent) for gated work.

## Reliability

- Jobs are dispatched at most once and persisted.
- The scheduler, workers and proactive loops are supervised and restarted by
  the supervisor.
- Learned proactive trust persists across restarts; the suggestion inbox itself
  is in-memory and is lost on restart (cards already dispatched to Kanban are
  durable).

## Configuration

See `[scheduler]`, `[automations]`, `[autonomy]`, `[service]` and the proactive
plugin settings in `phoenix.toml.example`.

## Monitoring

```powershell
phoenix service logs
phoenix jobs list
phoenix failures
```

## Related documentation

- [`../architecture/PROACTIVE_ENGINE.md`](../architecture/PROACTIVE_ENGINE.md)
- [`../architecture/MULTI_AGENT.md`](../architecture/MULTI_AGENT.md)
- [`CONFIGURATION.md`](CONFIGURATION.md)
