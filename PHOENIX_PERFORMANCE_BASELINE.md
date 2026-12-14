# Phoenix performance baseline

No measurements exist yet. Nothing in this file is a claim until a command and its context are
recorded next to the number.

## Method (from the plan, section 11 R05)

For every measurement record: units, sample count, percentiles where meaningful, concurrency,
duration, dataset size, hardware, model/provider, workload and whether an external dependency was
involved. Define the threshold and workload for a release profile BEFORE running the benchmark.
Establish an isolated reference and a staged provider baseline separately. Keep raw fixture timing
local and associate regression points with redacted trace IDs.

## Measures to capture

| Measure | Capture points | Threshold |
|---|---|---|
| Time to first streamed text | client submit/admission -> first visible token | TBD (define before measuring) |
| Terminal turn latency | admission -> terminal event | TBD |
| Collaboration propagation | committed version/event ID -> each observer's applied version | TBD |
| Scheduling latency and backlog | intended fire time -> admission -> claim -> outcome | TBD |
| Worker fan-out, load, budgets | per-run/per-workspace children, queued steps, provider attempts, spend | TBD |
| Recovery and durability | fault time -> first readiness -> first recovered operation; before/after digests | TBD |
| Cold/warm startup, idle/peak memory, CPU | process metrics | TBD |
| Model calls and tokens per successful task | usage records | TBD |

## Recorded results

_(empty - no benchmark has run yet)_
