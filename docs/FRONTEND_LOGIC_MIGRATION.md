# Moving the frontend's logic to the runtime

The operator UI in `apps/frontend` was written for a FastAPI gateway. It
carries about 1.7 MB of TypeScript in `src/lib`, and most of it is not UI:
it is API clients, payload mappings, projections, filters, orderings and
validators.

This document is the plan for moving that logic into the Rust runtime, so
the browser keeps the UI and the server keeps the rules.

## The rule

A rule moves to the server when it depends only on server data. It stays in
the browser when it needs something the server does not have.

| Moves to Rust | Stays in the browser |
| --- | --- |
| payload mappings (`toX()`, `normalizeX()`) | React hooks and component state |
| projections and derivations over server rows | the local clock and the local calendar |
| orderings, filters, totals, labels | local storage and the IndexedDB archive |
| validators and gates over a server payload | media, clipboard, downloads, the DOM |
| aggregations over several server routes | the toast stack, the sound, the toast timers |

The test is simple: *could the server answer this from what it stores?* If
yes, the answer belongs to the server. If it needs the operator's clock or
their disk, it belongs to the browser.

## Why the server is the right home

The UI is a client of **measured** state. A rule that runs in the browser
runs on data the browser reshaped, so two browsers can disagree about the
same server row — and a rule that runs on the server cannot. The server
also owns the data, so a rule that needs a join (a run's conversation's
title, a task's goal) can do the join instead of shipping two payloads
and asking the browser to correlate them.

## The pattern

Five steps, per surface:

1. **Name the contract.** The shape the UI reads, with `Option` for every
   field the server may not report. An absent field is `None`, never a
   guessed default; an unknown enum value is carried verbatim.
2. **Put the contract in `crates/kernel/phoenix-contracts`.** One module per
   surface, with the rules and their unit tests. The crate has no
   dependency on the runtime: it is the shape, not the plumbing.
3. **Make the route publish it.** The handler builds the contract and
   serialises it. Where the route already answers with the contract's
   fields, nothing changes; where it does not, the handler adds the fields
   it can measure.
4. **Thin the client.** The mapping function goes; the fetch stays, and the
   type stays so the compiler still checks the UI. The client becomes a
   fetch and a cast.
5. **Move the tests.** Each assertion about a moved rule becomes a Rust
   test next to the rule. The frontend keeps the assertions about what
   stayed.

## The first surfaces

`crates/kernel/phoenix-contracts` now holds:

| Module | What it owns |
| --- | --- |
| `notifications` | the record and the list envelope, the urgency ladder and its rank, the badge label, the newest-first order, the operator's filter |
| `skills` | the skill row and the catalogue |
| `console` | the console's counters and the console's run rows |
| `capabilities` | the four capability switches, and the "not reported" third state |
| `feedback` | the rating tally and its per-category breakdown |

The routes that publish them: `GET /api/notifications`,
`GET /api/notifications/unread-count`, `POST /api/notifications/read-all`,
`GET /api/skills`, `GET /api/console/stats`, `GET /api/console/runs`,
`GET /api/features`, `GET /api/threads/{id}/runs/{run}/feedback/stats`.

## What the evidence says about the rest

The migration was scoped by measurement, not by hope. A script read every
route the Alpha clients use, fetched it from a live runtime, and compared
the keys it answers with the keys each client reads:

- **98 client files, 383 route literals.**
- **167 routes** the runtime already serves.
- **Only 4 client files** had any key overlap at all with what the runtime
  answers, and even that was a single shared key.

The reason is not that the field names drifted. It is that **the contracts
and the runtime are different models**:

| Alpha contract | What Phoenix stores | The gap |
| --- | --- | --- |
| a context-window *policy* (`declared_input_window`, `usable_input_window`, `reserved_tokens`, `clamped`, `escalation_candidate`) | a model's `context_window` and `max_output_tokens` | the policy does not exist; it has to be designed, configured and computed |
| a reliability *matrix* over a workload ledger (`workloads[]`, `counts`, `truncated`) | run states (`completed`, `failed`, `cancelled`, `success_rate`) | the ledger does not exist; it is a different measurement |
| an integration report (manifest coverage, autonomy loops, the event bus, capability catalogue) | the mounted plugins and their states | the manifest does not exist |
| a host monitor (RAM, swap, CPU cores, disks, GPU, network interfaces) | run, thread and memory counts | a host-metrics collector does not exist |
| a benchmark *registry* (`name`, `version`, `cases`) | recorded results, aggregated per suite | the registry does not exist |

So the work splits into two kinds, and they are not the same size:

- **A mapping move.** The runtime stores the fact and the contract names it
  differently. The handler publishes the contract's fields. This is what
  the notifications, skills, console, capabilities and feedback surfaces
  were.
- **A missing feature.** The runtime does not store the fact at all. The
  work is a design, a schema and a handler — and it belongs to the
  runtime's own roadmap, not to a UI migration.

A migration that treats the second kind as the first produces a server
that answers fields it invented. The plan is therefore to move the mapping
work now, and to raise the missing features as the runtime work they are.

## The rules that stay, and why

These are not leftovers; they are the ones the server cannot answer:

- **`src/lib/history-store.ts`** — the browser's uncapped local archive, in
  IndexedDB. The server stores the turn; the archive is the operator's.
- **`src/lib/sse-reducer.ts`** — the stream consumer. It holds the frames
  that have arrived but not yet been folded, and the pending set that
  waits for the run's identity. That is a live client state, not a
  derivation of stored data.
- **`src/lib/notifications-model.ts`** — the toast stack, the sound, the
  local-clock quiet hours and the local-calendar day grouping. The
  preference gate is here too, and it moves when the preferences document
  does: the runtime still stores preferences as one row per kind and
  channel, not as the single document the contract describes.
- **`src/lib/voice.ts`, `src/lib/qr-*.ts`, `src/lib/speech.ts`** — the
  browser's media and camera.
- **`src/lib/http.ts`, `src/lib/api-client.ts`** — the transport itself.
  The relay in `src/lib/phoenix` is the same thing on the server side, and
  it is where a contract that has not moved yet is bridged.

## Running the two sides

```
cd apps/frontend
pnpm typecheck
pnpm test          # the assertions about what stayed

cd ../../crates
cargo test -p phoenix-contracts   # the assertions about what moved
cargo test -p phoenix-api         # the routes that publish the contracts
```

The UI and the runtime are verified together by
`docs/PHOENIX_FRONTEND_INTEGRATION.md`'s route sweep, which reads every
route the UI uses from a live runtime and reports which answer with live
data and which do not.
