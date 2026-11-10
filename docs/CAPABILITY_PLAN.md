# Making every feature work

Phoenix has a large surface: 52 CLI commands, 84 agent tools, 113 plugins and about
thirty API families. "The feature is there" is not the same as "the feature works",
and on this machine the difference is not academic — several things looked enabled and
were not.

This plan is therefore built on measurement first. Every phase ends with a probe that
*does the thing*, not with a flag that is on.

## The measured state

Sixty-four probes across the CLI, the API and the running service (2026-11-10):

| Layer | Result |
| --- | --- |
| The always-on service | Everything works there. Every API route answered, the store holds real goals, memory records and proactive candidates, 108 of 113 plugins active (the five disabled ones are opt-in agent middlewares). |
| The API | All routes answered. The store-backed ones have real data. |
| The CLI, outside the service | **14 surfaces are dead**: `plugins`, `threads`, `sessions`, `jobs`, `automations`, `kanban`, `board`, `memory`, `artifacts`, `effects`, `estop`, `audit`, `evolution`, `queue`. |
| The agent's own turn | `phoenix exec`, the app server, the TUI and ACP run with **no memory, no threads, no session search and no goals**, because they cannot open the datastore. |
| Features that are off | `deep_research` (now on), image generation, code mode, tool tiering, web crawl / render / archive, Letta, hooks, guardian, brain directives, OTLP, MCP servers. |
| Never verified | The agent's tool families beyond shell, filesystem and web; the browser; the proactive loop end to end. |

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
