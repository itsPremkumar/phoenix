# The operator UI on the Phoenix runtime

This document describes how the Alpha operator UI — the Next.js application in
[`apps/frontend/`](../apps/frontend/) — is connected to the Phoenix runtime
in [`crates/`](../crates/), what is connected, what is bridged, and what is
deliberately not connected.

## What is in this tree

```
apps/
  frontend/    the operator UI, a Next.js 15 App Router application
  backend/     a reference copy of the Alpha gateway's route declarations
  scripts/     the brand asset generator the UI's own test pins
crates/        the Phoenix runtime: the API, the agent, the storage
scripts/
  dev-web.ps1  starts the runtime and the UI together
```

The UI was copied whole from the Alpha project. Nothing in `apps/frontend/src`
was rewritten to accommodate Phoenix: the clients still address the gateway
below `/api`, the shapes they read are the shapes they always read, and the
test suite still pins the same contracts. What changed is the thing behind
`/api`.

## The shape of the wiring

The browser never addresses the runtime. Every `/api/*` request the browser
makes lands on the route handler in
[`apps/frontend/src/app/api/[...path]/route.ts`](../apps/frontend/src/app/api/[...path]/route.ts),
which relays it to the runtime and translates the contracts that differ.

```
browser ──/api/threads──▶ Next.js route handler ──/api/threads──▶ phoenix serve
                              (the relay)                              (Rust)
```

The relay is the only component that knows the runtime exists. The runtime's
address comes from `PHOENIX_API_URL` (default `http://127.0.0.1:8181`) and is
read on the server, so it never reaches the client bundle and cannot be
pointed elsewhere from the browser.

Three modules make up the relay:

| Module | Owns |
| --- | --- |
| [`rules.ts`](../apps/frontend/src/lib/phoenix/rules.ts) | which routes are connected, and the differences between the two contracts |
| [`transform.ts`](../apps/frontend/src/lib/phoenix/transform.ts) | the payload shape bridges |
| [`sse.ts`](../apps/frontend/src/lib/phoenix/sse.ts) | the streaming bridge |
| [`proxy.ts`](../apps/frontend/src/lib/phoenix/proxy.ts) | forwarding, authentication, and the failure contract |

## The failure contract

A route the runtime does not have answers `501` with a reason:

```json
{ "detail": "This surface is not implemented by the Phoenix runtime. ..." }
```

This matters because the UI is a client of *measured* state. A surface that
answered `200` with an empty body would render as "there is nothing here",
which is a claim the runtime never made. The UI's clients surface a failed
read as a failure with the server's reason, so an unimplemented surface reads
as unavailable, not as empty.

A resource the runtime *does* have but that does not exist keeps its own
answer: `404` with the runtime's `detail`. The relay only converts a `404`
whose body is empty — the runtime's own routing miss — into the `501` above.

## The contract layer

The runtime publishes the shapes the UI reads, in
[`crates/kernel/phoenix-contracts/`](../crates/kernel/phoenix-contracts/). A surface whose
contract and whose stored rows differ only in their names is a mapping the
server does; a surface whose fact the runtime does not store is a missing
feature, and the plan for those is in
[`docs/FRONTEND_LOGIC_MIGRATION.md`](FRONTEND_LOGIC_MIGRATION.md).

The routes that publish a contract today:

| Route | Contract |
| --- | --- |
| `GET /api/notifications` | the record, the list envelope, the order, the filter |
| `GET /api/notifications/unread-count` | the count and its badge label |
| `POST /api/notifications/read-all` | the number of records marked |
| `GET /api/skills` | the catalogue, with each skill's `enabled` |
| `GET /api/console/stats` | the counters, the agent roster, the tokens, the cost |
| `GET /api/console/runs` | the run rows, with the conversation's title |
| `GET /api/features` | the four capability switches, measured |
| `GET /api/threads/{id}/runs/{run}/feedback/stats` | the rating tally |

Two rules travel with every contract: an absent field is absent and never a
guessed default, and an unknown enum value is carried verbatim and never
coerced.

## The bridges

Fifteen routes differ enough between the two contracts to need a rule. The
remaining connected routes are forwarded unchanged.

| The UI's route | The runtime's route | Why |
| --- | --- | --- |
| `GET /threads` | `GET /api/threads` | the runtime names a conversation `id`; the UI's client reads `thread_id` |
| `POST /threads` | `POST /api/threads` | the UI sends `metadata.title`; the runtime reads a flat `title` |
| `POST /threads/search` | `POST /api/threads/search` | the UI pages with a limit and an offset; the runtime's search requires a query and does not page |
| `GET /threads/{id}/messages` | `GET /api/threads/{id}/messages` | the runtime stores content parts and tool calls; the UI reads a sequence-numbered row |
| `GET /threads/{id}/messages/page` | `GET /api/threads/{id}/messages/page` | the UI walks the history backwards; the runtime pages forwards |
| `POST /threads/{id}/messages` | `POST /api/threads/{id}/messages` | the runtime reads a flat `content` |
| `POST /threads/{id}/runs/stream` | `POST /api/threads/{id}/runs/stream` | the UI sends a graph input; the runtime reads a prompt. The answer crosses in a different streaming protocol |
| `GET /threads/{id}/runs/{run}/join` | `GET /api/runs/{run}` | the UI re-joins a run and expects an event stream; the runtime answers with the run's recorded state |
| `GET /scheduled-tasks` | `GET /api/automations` | the runtime's automations are the UI's scheduled tasks |
| `POST /scheduled-tasks` | `POST /api/automations` | the UI's draft names a title, a prompt and a schedule kind; the runtime names a job, a schedule and a payload |
| `GET /scheduled-tasks/{id}` | `GET /api/automations/{id}` | the same, for one job |
| `DELETE /scheduled-tasks/{id}` | `DELETE /api/automations/{id}` | the same |
| `GET /scheduled-tasks/{id}/runs` | `GET /api/automations/{id}/runs` | the same |
| `POST /scheduled-tasks/{id}/pause` | `POST /api/automations/{id}/disable` | the UI pauses a job; the runtime disables it |
| `POST /scheduled-tasks/{id}/resume` | `POST /api/automations/{id}/enable` | and enables it again |
| `POST /scheduled-tasks/{id}/trigger` | `POST /api/automations/{id}/run` | the UI triggers a job; the runtime runs it now |
| `GET /models` | `GET /api/models` | the UI's picker reads `models`; the runtime answers `data` |
| `GET /tools` | `GET /api/tools` | the UI's tool list reads `tools`; the runtime answers `data` |
| `GET /agents` | `GET /api/agents` | the UI's role picker reads `agents`; the runtime answers `data` |
| `GET /features` | `GET /api/features` | the runtime reports named features; the UI asks about four named switches |

### The streaming bridge

The two streaming protocols disagree in shape, not in meaning.

The runtime emits unnamed frames whose payload carries a `type`
discriminator:

```
data: {"type":"started","run_id":"run_1"}
data: {"type":"text_delta","run_id":"run_1","text":"Hello"}
data: {"type":"tool_call_started","run_id":"run_1","call_id":"call_1","tool":"fs_read","arguments":{...}}
data: {"type":"tool_call_completed","run_id":"run_1","call_id":"call_1","status":"completed","output":"..."}
data: {"type":"completed","run_id":"run_1","message_id":"msg_1"}
```

The UI's reducer reads named frames, and its `messages/partial` frames are
snapshots rather than increments. The bridge therefore:

- opens the stream with a `metadata` frame carrying the run's identity,
  because the reducer files every frame that arrives before one as pending;
- accumulates the text deltas and sends the running total, because a
  snapshot frame replaces the previous text rather than adding to it;
- files a completed call as a tool result against the call it answers;
- closes with an `end` frame, because a stream that never ends is a dropped
  connection as far as the reducer is concerned;
- gives every frame a numeric `id`, because the reducer orders the parts of
  one message by it.

A frame the reducer has no use for is dropped rather than smuggled across
under a different name.

### The history bridge

The UI's client walks a conversation history backwards: the first page is the
newest, and each page names the cursor of the page before it. The runtime
pages forwards, so the relay turns the cursor into an offset and reports the
cursor of the next, older page. The cursor is the number of messages still
older than the page just served, so it decreases as the walk continues — which
is exactly the contract the UI's walker validates.

The rows themselves are translated into the sequence-numbered shape the UI's
client reads. A tool result is filed against the call it answers and kept out
of the transcript: a tool output is not an answer, and the UI shows it as a
tool receipt.

### The two paths the merge doubled

The upstream merge that brought the parity branch into `main` left the
router with routes declared twice, and a route declared twice is not a
warning — axum refuses to build a router that has one, and the server dies
with it. The runtime could not start at all until the collisions were
settled:

| Path | Now | Why |
| --- | --- | --- |
| `/api/jobs` | the scheduler's job tracker | the path `phoenix jobs` and the web client read, so it keeps it |
| `/api/contracts/jobs` | the contract's jobs | the work a run hands off, with its own state filter and its own update route |
| `/api/memory/health` | the memory system's report | the agent-memory handler keeps the documented path |
| `/api/memory/extraction/health` | the extraction engine's health | the narrower automatic-capture report the memory engines keep |

Four routers were also merged into the transport twice. Each is merged once
now. None of the handlers changed; only the paths and the merges did.

The UI reads none of these paths directly, so the renames cost the UI
nothing.

## What is connected

`apps/frontend/scripts/phoenix-coverage.mjs` reads the paths the UI's
clients actually use and the runtime's own route table, and reports the
difference. At the time of writing:

| | Count |
| --- | --- |
| forwarded unchanged | 167 |
| bridged by a rule | 15 |
| not served by the runtime | 158 |

Run it with:

```
cd apps/frontend
node scripts/phoenix-coverage.mjs
node scripts/phoenix-coverage.mjs --json
```

A sweep of the routes the UI reads most, taken against a live runtime
through the relay, answered 65 of 75 with live data and reported the other
10 as not implemented:

```
200 GET  /api/health          200 GET  /api/ops/status        200 GET  /api/console/stats
200 GET  /api/models          200 GET  /api/ops/version       200 GET  /api/console/runs
200 GET  /api/tools           200 GET  /api/ops/runtime      200 GET  /api/console/usage
200 GET  /api/agents          200 GET  /api/ops/readiness    200 GET  /api/console/insights
200 GET  /api/plugins         200 GET  /api/ops/metrics      200 GET  /api/notifications/unread-count
200 GET  /api/features        200 GET  /api/ops/reliability   200 GET  /api/benchmarks/suites
200 GET  /api/threads         200 GET  /api/ops/advice       200 GET  /api/benchmarks/results
200 GET  /api/memory          200 GET  /api/ops/context-windows  200 GET  /api/side-effects
200 GET  /api/memory/status   200 GET  /api/ops/network      200 GET  /api/subagents
200 GET  /api/runs            200 GET  /api/ops/integration-health  200 GET  /api/checkpoints
200 GET  /api/usage           200 GET  /api/system/vitals    200 GET  /api/audit
200 GET  /api/goals           200 GET  /api/system/capabilities  200 GET  /api/intelligence/inventory
200 GET  /api/tasks           200 GET  /api/system/alerts    200 GET  /api/jobs
200 GET  /api/bots            200 GET  /api/system/history   200 GET  /api/approvals
200 GET  /api/swarms          200 GET  /api/system/processes 200 GET  /api/user-profile
200 GET  /api/groups          200 GET  /api/system/network/interfaces
200 GET  /api/groups/tree     200 GET  /api/skills
200 GET  /api/projects        200 GET  /api/workflows
200 GET  /api/automations     200 GET  /api/bots/templates

501 GET  /api/apex/sessions      501 GET  /api/peer-network/peers
501 GET  /api/companies          501 GET  /api/completion/scopes
501 GET  /api/channels           501 GET  /api/council/cases
501 GET  /api/harness/runs       501 GET  /api/enterprise/hierarchy
```

The 158 unavailable routes are the Alpha subsystems the runtime does not
implement: APEX sessions, the enterprise council and treasury, the harness
lab, the completion scopes, the company and channel surfaces, the multimodal
gateway, the slash-command registry, and the peer network. The relay answers
each of them with `501` and the reason, and the UI renders them as
unavailable.

### A note on the two counts

"Forwarded unchanged" is a claim about the *path*, not about the payload.
Most of the runtime's routes answer with `{"data": [...]}` — the envelope the
UI's clients already read — so they need no rule. A route that needs a
different envelope, a different identifier or a different streaming protocol
is in the table above, and there is no third case.

## Running it

```powershell
# One command: builds the runtime, starts it, waits for it, starts the UI.
./scripts/dev-web.ps1
```

Or by hand:

```powershell
# 1. The runtime.
cargo run -p phoenix-cli -- serve      # listens on 127.0.0.1:8181

# 2. The UI.
cd apps/frontend
pnpm install
pnpm dev                                # http://127.0.0.1:3000
```

The UI reads `PHOENIX_API_URL` for the runtime's address; `dev-web.ps1` sets
it for you. The runtime's own configuration is `phoenix.toml` at the repo
root, which is git-ignored because it names the credentials and the
database.

The UI does not need the runtime's machine token unless the runtime asks for
one: with `[auth] enabled = false` and no `[server] api_token`, the runtime
accepts the relay's requests. When `[server] api_token` *is* configured, set
`PHOENIX_API_TOKEN` in the UI's environment and the relay presents it — the
token never reaches the browser.

### The model

The runtime needs a provider. `phoenix.toml` names one; the committed
template is `phoenix.toml.example`, and the local file is git-ignored
because it names the credentials.

The provider's `base_url` stops at the API root, because the runtime appends
the wire path itself. For OpenRouter that means
`base_url = "https://openrouter.ai/api"` — the request goes to
`https://openrouter.ai/api/v1/chat/completions`, and a base that already
ends in `/v1` produces a URL with `/v1` twice and a `404` from the
provider.

`max_output_tokens` is the ceiling the provider is asked to reserve. It has
to fit the account's remaining credit: a provider that refuses for want of
credit says so in its own error, and the relay carries that reason to the
UI.

## Tests

```
cd apps/frontend
pnpm typecheck     # tsc --noEmit, 0 errors
pnpm test          # node --test src/lib/*.test.mjs
```

The wiring itself is covered by
[`apps/frontend/src/lib/phoenix/phoenix.test.mjs`](../apps/frontend/src/lib/phoenix/phoenix.test.mjs):
the rule table, the shape bridges, the streaming bridge (including a frame
split across two byte chunks), and the failure contract.

The runtime's own side is covered by `cargo test -p phoenix-api`.

## The Alpha gateway's route declarations

`apps/backend/` holds the thirteen Alpha gateway source files that a
handful of the UI's test suites read. Those suites are *contract pins*: they
assert that the route the client calls is the route the server declares, by
reading the server's own source. A pin that only checked a fixture would
drift from the server it describes.

Nothing in `apps/backend/` is started, imported or served. See
[`apps/backend/README.md`](../apps/backend/README.md) for what the pins mean
now that the runtime is the Rust one.

## Known limits

- **The model picker does not choose the model.** The UI sends the chosen
  model in the run's configuration; the runtime's admission reads a prompt and
  uses the configured default model. The picker shows the catalog the runtime
  reports, and the runtime's default is the one that answers.
- **A run's reasoning effort, delegation preference and swarm concurrency
  are not forwarded.** They are read by the runtime's own run boundary, which
  the relay does not reach.
- **The UI's own history archive is not the runtime's.** The runtime stores
  the turn; the browser keeps its uncapped local archive alongside it. The
  two are reconciled by the UI's existing merge, which recognises a streamed
  answer and the stored answer as one message because they carry the same run
  identity.
