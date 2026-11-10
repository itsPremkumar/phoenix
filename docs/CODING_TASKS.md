# Coding tasks

Phoenix's agent is a coding agent: it reads files, writes files, runs commands and
reads what those commands printed. This document describes what has to be true for
that to work, and what the operator has to set.

## The shape of a coding task

A coding task is a loop of *read*, *change*, *run*, *read the output*. The last step
is the one that is easy to get wrong: a command that fails is not a broken tool, it is
the evidence the next change is made from.

Three things have to hold for that loop to close:

1. the agent may run the toolchain the project needs;
2. the agent is told, up front, which executables those are;
3. the output of a command reaches the model.

A worked example, from a run against the default configuration:

```text
tool: tool_call failed: `uv` exited with code 1
>       assert add(2, 3) == 5
E       assert -1 == 5
1 failed in 0.05s
The test failed with `assert -1 == 5`. Now I'll fix `math_utils.py` to actually add:
tool: write agent-workspace/math_utils.py (update)
tool: tool_call finished
1 passed in 0.01s
```

The agent wrote the code, ran the test, read why it failed, changed the code, and ran
the test again. The second run is the point: without the output reaching the model,
the loop stops after the first failure.

## The shell allowlist

`[tools] shell_allowlist` is the list of executables `shell_exec` may run. It is a
safety boundary, so it is explicit and bounded: bare executable names, no paths, no
duplicates, no whitespace. `shell_exec` runs one of them with an explicit argument
vector and no implicit shell.

The list is in the tool description the model reads, and in the message the tool
returns when a program is refused or cannot be started:

```toml
[tools]
shell_allowlist = ["git", "node", "py", "python", "pip", "pytest", "uv", "cargo", "rustc"]
```

An allowlist the model has to discover by trial and error is an allowlist it keeps
guessing at, and every guess is a failed tool call.

`[security] allow_shell = true` turns the shell on. It also requires
`[security] process_sandbox` to be `trusted_local` (the operator trusts the
allowlisted binaries) or `os_enforced` (the platform backend contains them). A
`trusted_local` shell runs with a cleared environment except for a small allowlist,
so the program still has to be on `PATH`.

## A failing command is a result, not a broken tool

`shell_exec` reports three different things, and the agent treats them differently:

| Outcome | What the model sees | What it counts as |
| --- | --- | --- |
| the command ran and exited non-zero | the exit code, the stdout and the stderr | a result — the evidence to fix the failure |
| the program is not installed | the error and the list of executables that are | a result — a fact to act on |
| the program is refused, or the command timed out | the refusal or the timeout | a broken tool |

Only the third kind counts towards `agent.max_consecutive_tool_errors`. A run that
ends because three commands in a row failed is a run that was going nowhere; a run
that ends because three test runs in a row failed is a run that was doing its job.

## The output has to reach the model

The model reads the tool's content, not its structured payload. The shell tool
therefore puts the command's output into the content, under `--- stdout ---` and
`--- stderr ---`, bounded to the tool's output budget and trimmed from the middle so
that both the beginning and the end survive: a compiler's error is at the end of its
output and a test's summary is at the end of its log.

A command whose output the model cannot see is a command it cannot learn from.

## The toolchain the service can see

The service is the process that keeps running, so it is the process that has to see
the machine as it is now. On Windows the service reads `PATH` from the registry when
it starts, so a toolchain the operator installed after the last logon is available to
the agent without a logoff; the entries the service already had are kept behind the
registry's, so nothing that worked before stops working.

A path that is on the registry but points at a program that was removed is not the
service's fault to fix. The agent is told what it may run and what is actually
there, and it says so in its answer:

```text
could not run `python`: program not found. The allowlisted executables are: git, node, py, ...
```

## Running a task

```powershell
phoenix exec "In the agent-workspace folder, add a function that reverses a string and a test for it, then run the tests."
```

`phoenix exec` is one non-interactive turn. Useful flags:

| Flag | What it does |
| --- | --- |
| `--cd <dir>` | the directory the turn runs in |
| `--ephemeral` | do not persist the session to the datastore |
| `--sandbox <mode>` | `read-only`, `workspace-write` or `danger-full-access` |
| `-m <model>` | the model id from `[[models]]` |
| `--json` | the run as a JSONL event stream |

The configuration is discovered from the working directory, so a run started in
another directory needs `PHOENIX_CONFIG` set to the project's configuration file.
A relative `workspace_roots` entry is resolved against the working directory too, so
the run must start where that path makes sense.

## The embedded datastore and the always-on service

The embedded SurrealKV datastore allows exactly one process per directory. The
always-on service holds it while it runs, so a second Phoenix process — including
`phoenix exec` — cannot open it, and the agent runs without its memory context:

```text
the cognition layer could not be opened; it stays unavailable
```

That is a limitation of the storage engine, not of the agent. Two ways around it:

- run the task inside the always-on service, which already holds the datastore; or
- point the configuration at a shared SurrealDB server:

  ```toml
  [database.surreal]
  endpoint = "ws://127.0.0.1:8000"
  ```

  Every process then shares one server, and the memory layer is available to all of
  them.

## The live web

The web stack is keyless: every backend it reaches is free, needs no account and no
key. Turning it on gives the run `web_search` (a chain of backends that stops as soon
as it has enough), `web_extract` (read a page) and `web_sources` (the catalogue), and
`deep_research` (a staged pipeline that opens the pages it cites) has its own switch:

```toml
[tools]
web = true
deep_research = true
```

The chain is ordered by how much a backend can be trusted, and the answer says which
backends spoke and which did not:

```text
Backends that answered: mwmbl, openalex, crossref, wikipedia, arxiv
Did not answer: marginalia (timed out)
```

A search that names no backend costs one round trip rather than twenty: the chain
stops as soon as it has enough.

### Confirming a model's capabilities

Phoenix never infers a model's capabilities from its name. A model whose tool-calling
capability is not confirmed is reported as unverified on every turn:

```text
model `qwen3.8-27b` has no verified tool calling capability
```

The operator confirms it in the model entry, and only the capability that is meant
has to be named:

```toml
[[models]]
id = "qwen3.8-27b"
provider = "ovh"
model = "Qwen3.8-27B"
capabilities = { tool_calling = "supported" }
```

## The model

The agent is only as good as the model behind it. A model whose tool-calling
capability is not verified still works, but Phoenix says so on every turn:

```text
model `nemotron` has no verified tool calling capability
```

A model that can call tools reliably, and that can read a compiler error, is what
makes the loop close.

### Free models

Four ways to run without a paid provider, and what each one costs:

| Source | Key | Limit | Note |
| --- | --- | --- | --- |
| A keyless free endpoint | none | the provider's own | No account, no sign-up; the strong open models are served this way |
| A local Ollama model | none | none | Free and unlimited; the models already installed on a machine are usually small |
| A provider's free tier | usually one | per minute | A rate limit is not a failure, but the run has to wait it out |
| The OpenCode Zen gateway | none, for OpenCode clients only | the account's allowance | The free models there are meant to be used through OpenCode, so Phoenix does not borrow that identity |

A keyless endpoint is the one an always-on agent can lean on: there is nothing to
expire, nothing to rotate and nobody to sign up. One that answers tool calls well:

```toml
[[providers]]
id = "ovh"
enabled = true
kind = "open_ai_compatible"
base_url = "https://oai.endpoints.kepler.ai.cloud.ovh.net/v1"
timeout_ms = 180000

[[models]]
id = "qwen3.8-27b"
provider = "ovh"
model = "Qwen3.8-27B"
context_window = 65536
max_output_tokens = 4096
tools = true
```

`tools = true` confirms the model's tool-calling capability, which is otherwise
reported as unverified on every turn.

A shared free tier answers a rate limit with a one-second hint and then answers the
next request the same way. Phoenix retries on the *later* of the provider's hint and
its own backoff, so the run rides the limit out instead of ending on it:

```text
retryable stream-open failure; retrying provider=openrouter model=nemotron attempt=3
```

### Small models and the tool catalogue

Every tool is sent on every model call, and a small model drowns in a large
catalogue: it stops calling tools and starts writing the call as text. The
progressive disclosure bridge keeps the core tools — read a file, change a file,
publish a plan — visible and puts the rest behind a search:

```toml
[tools]
tool_search = "auto"
```

That is what makes a local model usable. A run against a local model then looks
like this:

```text
tool: write probe.txt (add)
```

and the file is on disk.

The bridge costs a search before every tool it hides, so it is a switch rather
than a default: leave it `off` for a model that handles the whole catalogue, and
turn it on for a small one.

The bridge is a pass-through, and it decides a call the way the inner tool's own
decision does. Enabling the shell with a bounded allowlist is the operator's
consent, and that consent is the same whether the model names the tool directly
or finds it through the bridge.
