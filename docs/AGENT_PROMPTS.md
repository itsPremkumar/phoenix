# Five work items, five agents, no collisions

Phoenix is a local-first AI agent platform written in Rust. This machine runs an
always-on installation of it: a supervisor that keeps the server alive, a watchdog
that repairs it every minute, and an agent that can search the web, run commands and
write code.

Five agents are working on it in parallel, each in its own git worktree, each owning
a different set of files. The prompts below are complete briefs: paste one into an
agent and it has everything it needs.

The plan these come from is `docs/CAPABILITY_PLAN.md`. The measurement that
motivated it is `scripts/probe_capabilities.py`.

## The ground rules (every prompt repeats them)

```powershell
# 1. Work in your own worktree. Never on main.
cd C:\Users\PREM KUMAR\Videos\phoenix
phoenix worktree create <your-name>          # -> .phoenix-worktrees\<your-name>
cd C:\Users\PREM KUMAR\Videos\phoenix\.phoenix-worktrees\<your-name>

# 2. The build directory is shared; the lock serialises the builds. That is fine.
$env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'

# 3. The tests need a writable TEMP. The default one is not writable here.
New-Item -ItemType Directory -Force -Path "$env:CARGO_TARGET_DIR\tmp" | Out-Null
$env:TEMP = "$env:CARGO_TARGET_DIR\tmp"; $env:TMP = $env:TEMP

# 4. The operator's configuration is untracked and shared. Point at it; do not edit it.
$env:PHOENIX_CONFIG = 'C:\Users\PREM KUMAR\Videos\phoenix\phoenix.toml'

# 5. The always-on service (127.0.0.1:8181) and the shared datastore server
#    (127.0.0.1:8000) are live and other agents are using them. Do not stop them,
#    do not point your worktree at a different store, do not change their ports.

# 6. The default model is qwen3.8-27b on the keyless OVH provider. Free models
#    rate-limit (30-60 second pauses). The retry rides the limit out, so a turn can
#    take a minute. That is the provider, not your bug.

# 7. Commit on your branch with a conventional message. Do not push.
git commit -m "feat(scope): what changed and why"
```

---

## Agent 1 — the capability harness

```text
You are working on Phoenix, a local-first AI agent platform in Rust. The repository
is C:\Users\PREM KUMAR\Videos\phoenix. Four other agents are working on it in
parallel, each in its own git worktree. Your work item is the capability harness:
the command that proves, rather than assumes, that every feature of the agent works.

WORK IN YOUR OWN WORKTREE (never on main):
  cd C:\Users\PREM KUMAR\Videos\phoenix
  phoenix worktree create agent-harness
  cd C:\Users\PREM KUMAR\Videos\phoenix\.phoenix-worktrees\agent-harness

ENVIRONMENT (do this in every shell you use):
  $env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
  New-Item -ItemType Directory -Force -Path "$env:CARGO_TARGET_DIR\tmp" | Out-Null
  $env:TEMP = "$env:CARGO_TARGET_DIR\tmp"; $env:TMP = $env:TEMP
  $env:PHOENIX_CONFIG = 'C:\Users\PREM KUMAR\Videos\phoenix\phoenix.toml'
  The always-on service on 127.0.0.1:8181 and the shared datastore on
  127.0.0.1:8000 are live and other agents use them. Do not stop them, do not
  repoint the store, do not change the ports.
  The operator's phoenix.toml is untracked and shared: point at it with
  PHOENIX_CONFIG, never edit it. Put defaults in the code and say so in the
  commit message.
  The default model is qwen3.8-27b on a keyless free provider. It rate-limits for
  30-60 seconds at a time; the retry rides it out. A turn can take a minute. That
  is the provider, not your bug.

WHAT ALREADY WORKS (do not rebuild it):
  - The always-on service: `phoenix service install --with-tray` registers the
    supervisor task (com.phoenix.agent), the watchdog task (com.phoenix.watchdog,
    one `phoenix service ensure` pass per minute) and the tray. `phoenix service
    status` shows the state, the heartbeat age and the watchdog.
  - The agent can search the web, read a page, run commands and write code. A
    failing command is a result, not a broken tool: the command's output reaches the
    model, and only a broken tool ends a run.
  - The keyless free models are configured (qwen3.8-27b, gpt-oss-120b,
    llama3.3-70b on OVH; nemotron on OpenRouter as a fallback).
  - scripts/probe_capabilities.py already probes 51 surfaces and reports which
    are not clean. It is the seed of your command.

YOUR FILES (you own these; nobody else touches them):
  crates/hosts/phoenix-cli/src/ops/capabilities.rs   (new)
  crates/hosts/phoenix-cli/src/ops/mod.rs
  crates/hosts/phoenix-cli/src/cli.rs
  crates/hosts/phoenix-cli/src/main.rs
  scripts/probe_capabilities.py
  docs/CAPABILITY_PLAN.md                            (phase 0 section only)

FILES YOU MUST NOT TOUCH (other agents own them):
  crates/hosts/phoenix-cli/src/server/**            (the service and the store)
  crates/kernel/phoenix-config/**                   (the configuration)
  crates/hosts/phoenix-web/**  crates/plugins/tools/phoenix-tools/**
  crates/plugins/tools/phoenix-browser/**  crates/plugins/agents/**
  crates/plugins/models/**  crates/hosts/phoenix-supervisor/**
  crates/platform/storage/**  crates/plugins/proactive/**  crates/plugins/scheduling/**

THE WORK:
  1. Add a `phoenix capabilities` command that prints a matrix of every capability
     family and whether it works. One row per family: the web stack, the shell and
     the toolchain, the filesystem, the memory layer, the thread and session layer,
     the goals and the proactive engine, the automations and the scheduler, the
     browser, the desktop control, the model and the provider, the skills, the
     plugins, the always-on service itself.
  2. Each row must carry a state (working / off / blocked / broken), the switch that
     controls it, and the evidence the state was decided on. A row that says
     "working" must be based on something the command actually did: the probe
     writes a memory record and reads it back; it schedules an automation and sees
     it fire; it searches the web and extracts the page; it calls the model with
     tools. A flag that is on is not evidence.
  3. Probe the running service over HTTP (it holds the datastore, so it is the only
     process that can). The routes that answer today are listed in
     scripts/probe_capabilities.py; /api/system/capabilities returns the live tool
     catalogue, /api/ops/integration-health returns every plugin's state.
  4. Exit non-zero when a row that should be working is not, so the command can
     be a gate in CI.
  5. Keep scripts/probe_capabilities.py working; either the command uses it or it
     documents what replaced it.

THE GATE (all of it must pass before you commit):
  cargo test -p phoenix-cli --bin phoenix
  cargo clippy -p phoenix-cli --all-targets
  rustfmt --edition 2021 --check crates/hosts/phoenix-cli/src/ops/capabilities.rs
  phoenix capabilities            # from your worktree's build; it must print the
                                   # matrix and exit 0 on a healthy machine
  Add a test for the matrix: a family that is off must read "off" with a reason, and
  a broken family must make the command exit non-zero.

COMMIT:
  git commit -m "feat(cli): add the capability harness"
  Do not push. Report what the matrix says on this machine, and which rows are not
  working and why.
```

---

## Agent 2 — the live web family

```text
You are working on Phoenix, a local-first AI agent platform in Rust. The repository
is C:\Users\PREM KUMAR\Videos\phoenix. Four other agents are working on it in
parallel, each in its own git worktree. Your work item is the live web: the
capabilities that let the agent read the web like a modern assistant does.

WORK IN YOUR OWN WORKTREE (never on main):
  cd C:\Users\PREM KUMAR\Videos\phoenix
  phoenix worktree create agent-web
  cd C:\Users\PREM KUMAR\Videos\phoenix\.phoenix-worktrees\agent-web

ENVIRONMENT (do this in every shell you use):
  $env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
  New-Item -ItemType Directory -Force -Path "$env:CARGO_TARGET_DIR\tmp" | Out-Null
  $env:TEMP = "$env:CARGO_TARGET_DIR\tmp"; $env:TMP = $env:TEMP
  $env:PHOENIX_CONFIG = 'C:\Users\PREM KUMAR\Videos\phoenix\phoenix.toml'
  The always-on service on 127.0.0.1:8181 and the shared datastore on
  127.0.0.1:8000 are live and other agents use them. Do not stop them, do not
  repoint the store, do not change the ports.
  The operator's phoenix.toml is untracked and shared: point at it with
  PHOENIX_CONFIG, never edit it. Put defaults in the code and say so in the
  commit message.
  The default model is qwen3.8-27b on a keyless free provider. It rate-limits for
  30-60 seconds at a time; the retry rides it out. A turn can take a minute. That
  is the provider, not your bug.

WHAT ALREADY WORKS (do not rebuild it):
  - web_search works: a chain of 24 keyless backends (Mwmbl, Wiby, Wikipedia,
    Hacker News, Stack Exchange, GitHub, GitLab, OpenAlex, Crossref, arXiv,
    Europe PMC, the Bing and Google News feeds, Reddit, Mojeek, DuckDuckGo in three
    shapes, and more). The search stops as soon as it has enough results and
    reports which backends answered and which did not.
  - web_extract reads a page, and web_sources lists the catalogue.
  - The tool output reaches the model: a search's hits and a page's text are in the
    content the model reads, not only in a structured payload.

YOUR FILES (you own these; nobody else touches them):
  crates/hosts/phoenix-web/**
  crates/plugins/learning/phoenix-research/**
  crates/plugins/tools/phoenix-browser/**

FILES YOU MUST NOT TOUCH (other agents own them):
  crates/hosts/phoenix-cli/**            (the harness agent)
  crates/kernel/phoenix-config/**        (the configuration)
  crates/plugins/tools/phoenix-tools/**  (the tool surface agent)
  crates/plugins/agents/**               (the tool surface agent)
  crates/plugins/models/**               (the provider agent)
  crates/hosts/phoenix-supervisor/**     (the store agent)
  crates/platform/storage/**             (the store agent)
  crates/plugins/proactive/**  crates/plugins/scheduling/**   (the store agent)

THE WORK:
  1. Make the three web capabilities that are implemented but switched off work:
     web_crawl (a site's robots.txt is read and obeyed, the crawl stays on the
     host and inside the page budget), web_render (a page that builds itself with
     JavaScript is rendered in the local browser; nothing leaves the machine) and
     web_archive (the Internet Archive and Common Crawl are searched, for a page
     that is gone or has changed).
  2. deep_research is enabled but has never been exercised: make it open the pages
     it cites, and make it cite them. A research answer with no opened source is
     not a research answer.
  3. The browser tools (the plugin in crates/plugins/tools/phoenix-browser) must
     open a page, wait for it, and return what a reader would see. Chrome is
     already downloaded under %LOCALAPPDATA%\phoenix\browsers.
  4. Every result that reaches the model must be bounded and safe: untrusted page
     text is data, never instructions, and the existing screening must keep
     covering it.
  5. Write the missing tests: a crawl that obeys robots, a render of a JavaScript
     page, an archive lookup for a dead page, a research run that cites the pages
     it opened.

THE GATE (all of it must pass before you commit):
  cargo test -p phoenix-web -p phoenix-research -p phoenix-browser
  cargo clippy -p phoenix-web -p phoenix-research -p phoenix-browser --all-targets
  rustfmt --edition 2021 --check crates/hosts/phoenix-web/src/lib.rs
  Prove each capability end to end against the live web (the free backends answer
  from this machine; a local probe is fine). Record what you saw.

COMMIT:
  git commit -m "feat(web): make crawl, render, archive and deep research work"
  Do not push. Report which capabilities now work, and the URLs you proved them
  against.
```

---

## Agent 3 — the agent's tool families

```text
You are working on Phoenix, a local-first AI agent platform in Rust. The repository
is C:\Users\PREM KUMAR\Videos\phoenix. Four other agents are working on it in
parallel, each in its own git worktree. Your work item is the agent's tool surface:
the tools the model can call, and the contract between what a tool returns and what
the model reads.

WORK IN YOUR OWN WORKTREE (never on main):
  cd C:\Users\PREM KUMAR\Videos\phoenix
  phoenix worktree create agent-tools
  cd C:\Users\PREM KUMAR\Videos\phoenix\.phoenix-worktrees\agent-tools

ENVIRONMENT (do this in every shell you use):
  $env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
  New-Item -ItemType Directory -Force -Path "$env:CARGO_TARGET_DIR\tmp" | Out-Null
  $env:TEMP = "$env:CARGO_TARGET_DIR\tmp"; $env:TMP = $env:TEMP
  $env:PHOENIX_CONFIG = 'C:\Users\PREM KUMAR\Videos\phoenix\phoenix.toml'
  The always-on service on 127.0.0.1:8181 and the shared datastore on
  127.0.0.1:8000 are live and other agents use them. Do not stop them, do not
  repoint the store, do not change the ports.
  The operator's phoenix.toml is untracked and shared: point at it with
  PHOENIX_CONFIG, never edit it. Put defaults in the code and say so in the
  commit message.
  The default model is qwen3.8-27b on a keyless free provider. It rate-limits for
  30-60 seconds at a time; the retry rides it out. A turn can take a minute. That
  is the provider, not your bug.

WHAT ALREADY WORKS (do not rebuild it):
  - The shell tool runs an allowlisted executable with an explicit argument vector
    and no implicit shell. The allowlist is in the tool description the model
    reads, and every refusal names it.
  - A command that ran and failed is a result, not a broken tool: the exit code, the
    stdout and the stderr are in the content the model reads, and only a broken
    tool (refused, timed out) counts towards agent.max_consecutive_tool_errors.
  - The tool-search bridge is registered where it is advertised, and it decides a
    call the way the inner tool's own decision does.
  - The filesystem tools, the patch tool and the live web tools work.

YOUR FILES (you own these; nobody else touches them):
  crates/plugins/tools/phoenix-tools/**
  crates/plugins/tools/phoenix-computer/**
  crates/plugins/tools/phoenix-skills/**
  crates/plugins/tools/phoenix-lsp/**
  crates/plugins/tools/phoenix-apply-patch/**
  crates/plugins/agents/phoenix-agent/**
  crates/plugins/agents/phoenix-agent-ai/**
  crates/plugins/agents/phoenix-agent-runtime/**
  crates/plugins/memory/**

FILES YOU MUST NOT TOUCH (other agents own them):
  crates/hosts/phoenix-cli/**            (the harness agent)
  crates/kernel/phoenix-config/**        (the configuration)
  crates/hosts/phoenix-web/**  crates/plugins/learning/phoenix-research/**
  crates/plugins/tools/phoenix-browser/** (the web agent)
  crates/plugins/models/**               (the provider agent)
  crates/hosts/phoenix-supervisor/**     (the store agent)
  crates/platform/storage/**             (the store agent)
  crates/plugins/proactive/**  crates/plugins/scheduling/**   (the store agent)

THE WORK:
  1. Exercise every tool family the model can call, and fix the ones that do not
     work. The families: memory (read, write, belief, consequence, experience,
     preference, tree, ground, forget), session search, the skill library and its
     management, the code index, the patch tool, the view tool, the todo and plan
     tools, the computer and desktop control, the multi-agent tools (list agents,
     message an agent, forge a specialist, acknowledge a message) and the context
     and compaction machinery.
  2. The contract is the point: what a tool returns is what the model reads. A tool
     whose result only reaches the structured payload is a tool the model cannot
     learn from. Audit every tool for that and fix the ones that fail. The shell
     tool is the reference implementation.
  3. The computer and desktop tools have never run on this machine. Make them
     work against the interactive desktop session, or say plainly which part
     cannot work here and why.
  4. The small-model path: a 3B model drowns in a 59-tool catalogue. Make the
     progressive disclosure bridge the default for small models (and keep it off
     for strong ones), and prove both paths work.
  5. Write the missing tests: one per family, asserting the tool did the work.

THE GATE (all of it must pass before you commit):
  cargo test -p phoenix-tools -p phoenix-agent -p phoenix-memory
  cargo clippy -p phoenix-tools -p phoenix-agent --all-targets
  rustfmt --edition 2021 --check crates/plugins/tools/phoenix-tools/src/lib.rs
  Drive one real turn per family and record what happened. A family with no probe
  is not done.

COMMIT:
  git commit -m "feat(tools): make every tool family work for the model"
  Do not push. Report the families that now work, and the ones that do not.
```

---

## Agent 4 — the shared datastore and the always-on loop

```text
You are working on Phoenix, a local-first AI agent platform in Rust. The repository
is C:\Users\PREM KUMAR\Videos\phoenix. Four other agents are working on it in
parallel, each in its own git worktree. Your work item is the state: the shared
datastore every Phoenix process uses, and the always-on loop that works while
nobody is watching.

WORK IN YOUR OWN WORKTREE (never on main):
  cd C:\Users\PREM KUMAR\Videos\phoenix
  phoenix worktree create agent-store
  cd C:\Users\PREM KUMAR\Videos\phoenix\.phoenix-worktrees\agent-store

ENVIRONMENT (do this in every shell you use):
  $env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
  New-Item -ItemType Directory -Force -Path "$env:CARGO_TARGET_DIR\tmp" | Out-Null
  $env:TEMP = "$env:CARGO_TARGET_DIR\tmp"; $env:TMP = $env:TEMP
  $env:PHOENIX_CONFIG = 'C:\Users\PREM KUMAR\Videos\phoenix\phoenix.toml'
  The always-on service on 127.0.0.1:8181 and the shared datastore server on
  127.0.0.1:8000 are live and other agents use them. Do not stop them, do not
  repoint the store, do not change the ports. Read them; do not restart them.
  The operator's phoenix.toml is untracked and shared: point at it with
  PHOENIX_CONFIG, never edit it. Put defaults in the code and say so in the
  commit message.
  The default model is qwen3.8-27b on a keyless free provider. It rate-limits for
  30-60 seconds at a time; the retry rides it out. A turn can take a minute. That
  is the provider, not your bug.

THE PROBLEM YOU ARE SOLVING (measured, not guessed):
  The embedded datastore allows one process per directory. The always-on service
  holds it, so every other Phoenix process is locked out of the state:
    - fourteen operator surfaces fail while the service runs (plugins, threads,
      sessions, jobs, automations, kanban, board, memory, artifacts, effects,
      estop, audit, evolution, queue), all with the same message about the
      datastore being in use;
    - the agent's own turn (phoenix exec, the app server, the TUI, ACP) runs with
      no memory, no threads, no session search and no goals.
  The fix being landed is a shared store: a local SurrealDB server on the loopback
  socket that the service keeps alive, so every process connects to the same data.
  The always-on service already registers a com.phoenix.store task for it and the
  watchdog starts it when it stops answering; the configuration points at
  ws://127.0.0.1:8000.

YOUR FILES (you own these; nobody else touches them):
  crates/platform/storage/phoenix-storage-surrealdb/**
  crates/hosts/phoenix-supervisor/**
  crates/plugins/proactive/**
  crates/plugins/scheduling/**

FILES YOU MUST NOT TOUCH (other agents own them):
  crates/hosts/phoenix-cli/**            (the harness agent, and the service wiring)
  crates/kernel/phoenix-config/**        (the configuration)
  crates/hosts/phoenix-web/**  crates/plugins/learning/phoenix-research/**
  crates/plugins/tools/**  crates/plugins/agents/**  crates/plugins/memory/**
  crates/plugins/models/**               (the provider agent)

THE WORK:
  1. Make the shared store the durable answer, not a one-off migration:
     - a client that cannot reach the store must say so precisely and retry with
       the right backoff, instead of the current "gave up after 6 attempts";
     - the namespace and database must be set on every connection, whichever
       endpoint is used;
     - a server that restarts must not lose or corrupt the data it serves.
  2. The supervisor's side: it must wait for the store before it starts the
     server, and it must report the store as a dependency in its health, so
     "the service is up" never means "the service is up but cannot reach its data".
  3. The always-on loop, end to end: a goal is enrolled by the proactive engine,
     the planner produces a plan, the subagent worker takes the tasks, the
     automations fire on schedule, the results land in the memory layer, and the
     operator sees it. Prove one full cycle and record it in the service log.
  4. The crash-loop cooldown and the watchdog must keep working when the store
     itself is the thing that died: the watchdog must repair the store, and the
     supervisor must not turn a store outage into a restart loop.
  5. Write the missing tests: a client against a remote store, a store that
     restarts, a supervisor that waits for it.

THE GATE (all of it must pass before you commit):
  cargo test -p phoenix-storage-surrealdb -p phoenix-supervisor -p phoenix-proactive -p phoenix-scheduler
  cargo clippy -p phoenix-storage-surrealdb -p phoenix-supervisor --all-targets
  rustfmt --edition 2021 --check crates/hosts/phoenix-supervisor/src/lib.rs
  Prove the loop: one cycle observed in the service log, with the run visible in
  the API.

COMMIT:
  git commit -m "feat(storage): make the shared datastore the durable answer"
  Do not push. Report what the loop did, and what happens now when the store dies.
```

---

## Agent 5 — the provider and model layer

```text
You are working on Phoenix, a local-first AI agent platform in Rust. The repository
is C:\Users\PREM KUMAR\Videos\phoenix. Four other agents are working on it in
parallel, each in its own git worktree. Your work item is the model layer: the
providers, the routing between them, and what happens when one of them is tired,
busy, slow or gone.

WORK IN YOUR OWN WORKTREE (never on main):
  cd C:\Users\PREM KUMAR\Videos\phoenix
  phoenix worktree create agent-models
  cd C:\Users\PREM KUMAR\Videos\phoenix\.phoenix-worktrees\agent-models

ENVIRONMENT (do this in every shell you use):
  $env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
  New-Item -ItemType Directory -Force -Path "$env:CARGO_TARGET_DIR\tmp" | Out-Null
  $env:TEMP = "$env:CARGO_TARGET_DIR\tmp"; $env:TMP = $env:TEMP
  $env:PHOENIX_CONFIG = 'C:\Users\PREM KUMAR\Videos\phoenix\phoenix.toml'
  The always-on service on 127.0.0.1:8181 and the shared datastore on
  127.0.0.1:8000 are live and other agents use them. Do not stop them, do not
  repoint the store, do not change the ports.
  The operator's phoenix.toml is untracked and shared: point at it with
  PHOENIX_CONFIG, never edit it. Put defaults in the code and say so in the
  commit message.
  The default model is qwen3.8-27b on a keyless free provider. It rate-limits for
  30-60 seconds at a time; the retry rides it out. A turn can take a minute. That
  is the provider, not your bug.

WHAT ALREADY WORKS (do not rebuild it):
  - Three keyless providers are configured: OVHcloud (qwen3.8-27b, gpt-oss-120b,
    llama3.3-70b), OpenRouter (nemotron, free tier) and a local Ollama.
  - A rate limit is ridden out rather than fatal: the wait is the later of the
    provider's hint and Phoenix's own backoff, so a shared free tier that answers
    "one second" every second does not end the run.
  - A base URL that already names the API version is not doubled, and the tool
    call arguments are sent in the shape each provider expects (the Ollama API
    takes them as an object, the OpenAI-compatible shape as a string).

YOUR FILES (you own these; nobody else touches them):
  crates/plugins/models/phoenix-models/**
  crates/contracts/phoenix-provider-types/**
  crates/plugins/learning/phoenix-evals/**
  crates/plugins/learning/phoenix-evolution/**
  crates/hosts/phoenix-api/src/routes/execution/**

FILES YOU MUST NOT TOUCH (other agents own them):
  crates/hosts/phoenix-cli/**            (the harness agent, and the service wiring)
  crates/kernel/phoenix-config/**        (the configuration)
  crates/hosts/phoenix-web/**  crates/plugins/learning/phoenix-research/**
  crates/plugins/tools/**  crates/plugins/agents/**  crates/plugins/memory/**
  crates/hosts/phoenix-supervisor/**     (the store agent)
  crates/platform/storage/**             (the store agent)
  crates/plugins/proactive/**  crates/plugins/scheduling/**   (the store agent)

THE WORK:
  1. Fallbacks: a model that is rate-limited or gone must hand the turn to the
     next configured model, and the handover must be reported, never silent. The
     operator has four models configured; none of them should end a run.
  2. Capability checks: a model whose tool calling is unverified is reported on
     every turn, which is noise once the operator has confirmed it. The
     configuration now confirms it with
     `capabilities = { tool_calling = "supported" }`, and a partial map must not
     demote the capabilities it does not mention.
  3. The keyless providers are the ones that work without an account, so they
     are the ones that must be reliable: a provider that answers slowly, answers
     with malformed tool arguments, or answers a stream that ends halfway must
     produce a clear error and a clean retry, not a broken run.
  4. The provider surfaces in the API (the model catalogue, the usage and the
     insight routes) must report what the operator needs to see: which model
     served a turn, what it cost, and which backends failed.
  5. Write the missing tests: a fallback that fires, a malformed tool argument
     stream, a rate limit that is ridden out, a provider that is unreachable.

THE GATE (all of it must pass before you commit):
  cargo test -p phoenix-models -p phoenix-provider-types -p phoenix-evals
  cargo clippy -p phoenix-models --all-targets
  rustfmt --edition 2021 --check crates/plugins/models/phoenix-models/src/lib.rs
  Prove a fallback with the live providers: make the default model fail on
  purpose (a bad model id in a copy of the configuration) and show that the turn
  completes on the next one.

COMMIT:
  git commit -m "feat(models): make the provider layer survive a tired provider"
  Do not push. Report which provider served the turn, and what happened when the
  first one was made to fail.
```

---

## Why these five do not collide

| Agent | Owns |
| --- | --- |
| 1 — harness | `phoenix-cli` command surface: `ops/`, `cli.rs`, `main.rs`, `scripts/`, the plan |
| 2 — web | `phoenix-web`, `phoenix-research`, `phoenix-browser` |
| 3 — tools | `phoenix-tools`, `phoenix-computer`, `phoenix-skills`, `phoenix-lsp`, `phoenix-apply-patch`, `phoenix-agent*`, `phoenix-memory*` |
| 4 — store | `phoenix-storage-surrealdb`, `phoenix-supervisor`, `phoenix-proactive`, `phoenix-scheduler` |
| 5 — models | `phoenix-models`, `phoenix-provider-types`, `phoenix-evals`, `phoenix-evolution`, the API's execution routes |

No file appears in two rows. `phoenix-cli/src/server/**` and `phoenix-config` are
being changed by the operator right now and are excluded from every row.
