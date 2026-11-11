# Making every feature work

Phoenix has a large surface: 52 CLI commands, 84 agent tools, 113 plugins and about
thirty API families. "The feature is there" is not the same as "the feature works",
and on this machine the difference is not academic — several things looked enabled and
were not.

This plan is therefore built on measurement first. Every phase ends with a probe that
*does the thing*, not with a flag that is on.

## The measured state

Sixty-four probes across the CLI, the API and the running service (2026-11-10),
before the shared store landed:

| Layer | Result |
| --- | --- |
| The always-on service | Everything works there. Every API route answered, the store holds real goals, memory records and proactive candidates, 108 of 113 plugins active (the five disabled ones are opt-in agent middlewares). |
| The API | All routes answered. The store-backed ones have real data. |
| The CLI, outside the service | **14 surfaces are dead**: `plugins`, `threads`, `sessions`, `jobs`, `automations`, `kanban`, `board`, `memory`, `artifacts`, `effects`, `estop`, `audit`, `evolution`, `queue`. |
| The agent's own turn | `phoenix exec`, the app server, the TUI and ACP run with **no memory, no threads, no session search and no goals**, because they cannot open the datastore. |
| Features that are off | `deep_research` (now on), image generation, code mode, tool tiering, web crawl / render / archive, Letta, hooks, guardian, brain directives, OTLP, MCP servers. |
| Never verified | The agent's tool families beyond shell, filesystem and web; the browser; the proactive loop end to end. |

That was the state before the shared store landed. The current state is in
[the evidence](#the-evidence-2026-11-11) below: the harness reads **69 probes,
0 failed, 5 off on purpose**, every one of the fourteen dead CLI surfaces
answers, and the CLI and the API see the same rows.

### The one root cause

Every one of those failures is the same sentence:

```text
the local datastore is in use by another process: the embedded SurrealKV engine
allows exactly one process per directory
```

The always-on service holds the embedded store, so every other Phoenix process is
locked out of the state. The repository already documents the answer — the storage
layer's own table says a *local server* with `ws://` on loopback is how "a local
server with several Phoenix processes" is meant to work — but nothing in the
installation does it, and the embedded store is what the service actually uses.

This one fact blocks more than everything else put together.

## Phase 0 — the harness (make it measurable)

Add `phoenix capabilities`: a command that probes every family and prints a matrix.
It must run *against the live service*, because that is the configuration that
matters, and each probe must do the thing:

| Probe | What it proves |
| --- | --- |
| write a memory record, read it back | the store and the memory layer |
| schedule an automation, watch it fire | the scheduler and the worker |
| create a goal with a plan, watch a subagent take a task | the goal and delegation layers |
| search the web, extract the page | the live web |
| take a screenshot, read a file, run a command | the tools and the sandbox |
| start a browser, open a page | the browser |
| call the model with tools | the model and the tool router |
| open a session, resume it | the thread and session layer |

Gate: every row reads *working*, or *off, on purpose* with a named reason.

## Phase 1 — one owner for the state (the blocker)

Two ways out. The first is the one the storage layer was designed for.

**Option A — a shared store (recommended).** Run SurrealDB in server mode on loopback
and point every process at it:

```toml
[database.surreal]
endpoint = "ws://127.0.0.1:8000"
```

Work: obtain the server (the `surrealdb-server` binary or the crate — the current
`surrealdb` dependency has no server mode, so this is the one new external piece);
migrate the existing embedded store once; make the watchdog supervise the store, so
the service never starts before the store answers; and make the service's own health
check include the store.

**Option B — the service becomes the agent's host.** The service already holds the
state and already serves it over HTTP; the surfaces become clients of it instead of
opening the datastore themselves. Bigger, and it removes the "one process owns the
disk" constraint entirely — but it is a client/server split across the whole CLI.

Gate for either: `phoenix exec` persists a session and recalls memory *while the
service runs*, and all fourteen CLI surfaces answer.

## Phase 2 — the features that are off

Each is a switch plus whatever it needs. Turning a flag on is not the work; the work
is the dependency it needs.

| Feature | Needs | Action |
| --- | --- | --- |
| `deep_research` | the web stack and the model | enabled; verify it cites pages it opened |
| `web_crawl` | `robots.txt` obedience, a page budget | enable, then verify the crawl stays polite |
| `web_render` | the local Chrome build (already downloaded) | enable, then verify a JavaScript page renders |
| `web_archive` | the Internet Archive and Common Crawl | enable, then verify a dead page is found |
| `tool_tiering` | nothing | enable for the small models: the catalogue is sent whole today |
| `code_mode` | a model that can call one tool at a time | enable for the small local models |
| `letta` | the shared store | enable after Phase 1 |
| `hooks` | hook definitions | configure a real pre/post tool hook |
| `guardian` | a reviewer model | enable once the model is reliable enough to review |
| `brain` | directive files | write the directives the agent should always follow |
| `commands.toml` | the catalogue | populate it with the commands this project uses |
| `otel` | a collector endpoint | configure one if the operator wants traces |
| `mcp` | MCP servers | add the servers the operator actually uses |
| image generation, TTS, STT | a paid provider | deliberately off, with the reason recorded |

Gate: the harness reports each as working, or off on purpose.

## Phase 3 — the agent's tool families

With the store shared, drive one turn per family and assert the tool did its work:
`memory_*`, `session_search`, `cronjob_manage`, `skill`, `skill_manage`, `checkpoint`,
`council`, `mixture`, `code_index`, `view_image`, `text_*`, `apply_patch`,
`computer_observe` / `computer_act`, the browser tools, the multi-agent tools
(`list_agents`, `send_message`, `forge_specialist_bot`, `acknowledge_agent_message`).

The families that need something *outside* the machine are the ones to plan for:
computer control needs an interactive desktop session (the service runs in session 1,
so this should work — it has never been exercised), and the browser needs the Chrome
build (present).

Gate: every family has a probe row that passes.

## Phase 4 — the always-on loop, end to end

The point of the always-on service is that the agent works *while nobody is there*.
So prove the loop: a goal is enrolled by the proactive engine, the planner produces a
plan, the subagent worker takes the tasks, the automations fire on schedule, the
results land in memory, and the notifications go out — with the watchdog repairing the
supervisor if it dies mid-run.

Gate: one full cycle observed in the service log, with the run visible in the API.

## Phase 5 — the gates

- `phoenix capabilities` runs in CI against a live service and fails on a red row.
- The service's own health check includes the store and the model provider, so a
  provider outage is visible in `phoenix doctor` rather than in a failed task.
- Every fix in this plan lands with the probe that would have caught it.

## The order

1. Phase 0 — the harness. Nothing else can be claimed until "working" is measurable.
2. Phase 1, Option A — the shared store. It unblocks fourteen CLI surfaces and the
   agent's memory in one move.
3. Phase 2 — the switches, cheapest first.
4. Phase 3 — the tool families.
5. Phase 4 — the always-on loop.

Phases 2 to 4 are configuration and verification. Phase 1 is the only one that
needs new machinery, and it is the one that unblocks the rest.

## The evidence (2026-11-11)

Final state: `phoenix capabilities --deep` reads **58 probes, 0 failed, 2 off on
purpose** — every CLI surface, every API family, every feature row, and the
functional probes (memory roundtrip, thread roundtrip, automation watched while
it fired, a live agent turn the model answered, store health, board roundtrip)
all read *working*. The two off rows are deliberate: `identity` (authentication
off on this single-operator machine) and `channels` (not ported, by request).
The independent probe script (`scripts/probe_capabilities.py`) agrees: 51
probes, 0 not clean.

Every claim below is a probe that did the thing, run against the live service.

**Phase 0 — the harness.** `phoenix capabilities [--deep] [--json]` is
implemented (`crates/hosts/phoenix-cli/src/ops/capabilities.rs`). It probes the
CLI surfaces by running the operator's own binary, the API families against the
live service, the service's own feature report (every row reads *working* or
*off* with a named reason), and the functional roundtrips: a memory record
written, read back and withdrawn through the API; a thread opened, appended and
read back; the coordination board posted, listed and marked read from the CLI's
own store connection; the datastore health from a second process. `--deep` adds
an automation scheduled and watched while it fires, and one full agent turn.
Exit code 1 on any red row — the Phase 5 gate, verified (fast matrix exits 0,
the deep matrix exited 1 while the free provider's circuit breaker was open).

**Phase 1 — the shared store.** Live. The always-on service supervises a local
SurrealDB server (`com.phoenix.store` task, `surreal.exe` 4.0.0,
`127.0.0.1:8000`) serving the same `phoenix.surrealdb/` directory the embedded
engine used — zero-copy migration. Every process connects over
`ws://127.0.0.1:8000` (root user, password in the OS-protected store.pass file,
never in configuration as a literal). Verified: all fourteen dead CLI surfaces
answer while the service runs; `phoenix exec` composes its runtime, creates a
thread through the shared store, and the thread is read back by a separate CLI
process; substrate memory tools reach the agent's turn; `phoenix memory list`
sees records the API wrote and vice versa.

Three real bugs were found by the probes and fixed on the way:

* `board` was a stub — `list_board_messages` et al. reported "not yet exposed
  by a typed repository". A typed `BoardRepository` contract, the
  `SurrealBoardRepository` implementation and the `phoenix_board_message` schema
  landed (4/4 repository tests), and the facade delegates to it.
* `phoenix memory` failed twice: first an ungranted `routes.register` (the CLI
  host now grants what the service host grants), then "must be bound to an
  owner" (the commands now bind `LOCAL_OWNER_SCOPE`, the same owner the
  auth-off service scopes to).
* Memory records written through the API were invisible to the default list and
  to retrieval: the compat write path defaulted `workspace` to `main` while
  every read filters `workspace` = `workspace`. Fixed at the write path's
  default.

**Phase 2 — the switches.** Enabled and verified live: `web_crawl`,
`web_archive`, `web_render` (flags on; the crawl/render/archive tools are
registered and gated by robots and page budgets), `code_mode = bridge` — which
exposed another real bug: the program tool was only registered in
`ToolRegistry::with_policy`, never in `plugin_host`, the constructor the server
composition uses, so the flag was on and the tool absent. Fixed with a shared
`clamped_code_mode` helper used by both constructors; the tool is now in the
live registry. `tool_search = auto` (threshold 24) is active — the model's
catalogue is narrowed and the deferrable tools (web, memory, kanban…) are
reachable through `tool_search`/`tool_describe`/`tool_call`, observed live in a
completed turn. `letta` is enabled against the shared engine (its service binds
`SurrealEngine::from_shared_db`). `[brain]` is on with operator directives
(`SOUL.md`, `USER.md` written; the service reports both loaded as core files).
`commands.toml` carries the project's commands (`/verify`, `/capabilities`,
`/platform-status`). A real `PreToolUse` hook (`node scripts/hooks/
guard-harness.js`) denies `fs_write` into `harness/` and `runs/harness/`,
tested at the process level (deny for harness paths, allow for others).
`orchestrator.guardian` is on. Image generation, TTS, STT and OTel stay off
with named reasons; `channels` is off by request.

**Phase 3 — the tool families.** Exercised live in completed agent turns:
`memory_recall` (hybrid retrieval returned a real record the model quoted
verbatim), `message_search` and `context_history_search` (session-search
family), the discovery trio (`tool_search`, `tool_describe`), plus the memory
write/read/list surfaces from both the CLI and the API. The web stack's full
live acceptance (search → extract → cited answer → durable run) is recorded in
`docs/PHOENIX_REAL_AGENT_ROADMAP.md` from the previous session. Two small-model
robustness bugs surfaced and were fixed: a model that quotes integers
(`"limit": "1"`) used to lose the whole run to the consecutive-error guard —
arguments are now coerced to the schema's declared types before validation
(one-way and lossless; the number-where-string-expected case stays rejected by
test); and provider transport errors now flatten reqwest's source chain, so
"error decoding response body" carries the actual cause (observed live:
"request or response body error: operation timed out").

**Phase 4 — the always-on loop.** The automation scheduler fires one-shot jobs
end to end (scheduled a `system_event` job ~10s out; `last_status: ok`, run
recorded, event enqueued into a thread). The watchdog repaired a killed
supervisor live: process terminated, the watchdog restarted it, heartbeat fresh,
health 200, start counter incremented. The durable `[scheduler]` job worker
with real model calls was verified live in the previous session.

**Phase 5 — the gates.** `phoenix capabilities` exits non-zero on a red row
(verified). `phoenix doctor` gained `models.reachable`: a live catalogue read
per enabled provider (ollama answered, ovh answered, openrouter rate-limited →
warning), next to the existing storage check ("SurrealDB connected and Phoenix
schema is current").

**What is still open.** Two real defects were found by the follow-up pass and are
fixed; the rest is verification that needs a quieter provider hour.

* **The owner label was split.** The server composition and the operator's
  commands bound the store with the literal `local`, while the API resolved the
  local, authentication-disabled operator to `LOCAL_OWNER_SCOPE` (`local-user`).
  Two labels for one operator means two disjoint sets of rows: a query showed 42
  threads under `local-user` and 19 under `local`, with **no overlap**, so
  `phoenix threads list` and `/api/threads` never showed the same thread and
  `queue` across the boundary reported "thread not found". Everything now binds
  `LOCAL_OWNER_SCOPE`, and the storage layer carries an idempotent repair that
  rewrites the rows written under the old label on every open. The repair reads
  the owner-scoped table list from the schema itself, so a table that gains an
  owner field is covered without a second list to keep in step.
* **The retention expiry was dropped on read.** The substrate wrote `expires_at`
  and `valid_until` as two different things — the retention expiry and the
  validity window — but the read struct had no `expires_at` field and answered
  with the validity window, so every retained record read back with no expiry at
  all. The field is read now, with the validity window as the fallback for
  records written before it.
* **The memory never learned.** The substrate schema added `pillar`, `category`
  and `trust` to `memory_item`. SurrealDB applies a field's default when a
  record is *created*, not when another field of an older record is updated, so
  every record written before those fields existed carried no value for them —
  and reading such a record back failed to coerce the missing value. The
  reinforcement that every recall performs therefore failed for every older
  record: the agent recalled them and the memory never learned from any of
  them. The storage layer now backfills the missing values, and the harness
  walks the store's own records to prove that each one can be reinforced.

The remaining in-turn families (`council`, `mixture`, `code_index`,
`view_image`, `computer_observe`/`act`, browser navigation) were **not registered
in the hosted registry at all** — the hosted registry starts from the opt-in
web and browser specs, and the rest of the built-in catalogue is built by the
filesystem plugin, which exposes nine filesystem tools and keeps the rest. The
implementations and their policy gates existed; the registration did not. Each
family is now its own plugin with its own identity and configuration boundary,
and the catalogue's own gates decide whether it is offered at all.

The configuration was hiding two of them. The `[[tools.hooks]]` table sat in the
middle of the `[tools]` section, and every setting after it — `browser = true`
and `deep_research = true` among them — became a key of the *hook* table. So
`[tools] browser = true` never reached the tool policy, and the browser tools
were absent while the configuration claimed they were on. The hooks table now
sits at the end of the section, and the browser family is registered.

The full Phase 4 proactive cycle (goal → planner → subagent worker → memory →
notification) is the remaining open work. What is proven of it so far: a goal
enrolled through `POST /api/autopilot/goals` is taken up by the engine, which
drives it through recon, planning, staffing and supervision and records every
failure on the goal instead of swallowing it. A goal decomposed by the planner
became a six-task dependency DAG; the goal was activated; the subagent worker
claimed the first task and ran it; and the task's deliverable — a written scope
note under the workspace — was on disk afterwards. The task was still recorded
as *failed*, because the attempt exhausted the per-specialist token cap
(`40_000` for the planner role) on a context that carried the whole plan.

Two things stopped the cycle short of a completed task, and neither is a defect
in the loop: the free provider rate-limits, and that token cap. The autopilot
also had to be *reachable*: the engine was created and then discarded, so the
one call that enrolls a goal could not find it.

One pre-existing failure remains in the storage crate, and it is not part of
this plan: `e2e_tier1_tier2` fails three of its tests — the two reconcile
tests and the empty-content one. It was measured against the base commit's
storage source, where the same three fail, so it predates the work here and is
not weakened to make it pass.

