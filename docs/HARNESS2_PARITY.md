# Harness² — recursive agent harnessing in Phoenix

Phoenix ports [google-research/harness2](https://github.com/google-research/harness2) (Apache-2.0)
into Rust, as `crates/plugins/learning/phoenix-harness`. This note records what the port covers, what it
changes, and what it does not.

The port keeps the reference implementation's **algorithm**, its **prompts**, its **evidence
layout** and its **leak guards**. It replaces the reference's **plumbing** with Phoenix's: the
model router, the tool registry, the agent runtime, the SQLite store and the configuration.

---

## 1. What the method is

A **harness** is the system around a model: the system prompt, the standing rules, the durable
memory, the tool guidance, the skills, the sub-agents, the helper scripts and the hooks.
**Harnessing** is the process of optimising that system, with the model weights fixed.

The method connects two levels of recursion:

1. **Task-level recursion** refines the harness for the task in front of you through a
   contrastive **Propose — Probe — Compose** step. It needs no ground-truth verifier, because
   the contrast *between* executions is the evidence.
2. **Harnessing-level recursion** distils the experience of an adopted harness into a
   persistent, per-domain library that later tasks read before they make their own edits.

The pipeline, per task and per mode:

```text
k shared base rollouts
  -> propose:  k candidates on the INVARIANT dimension  (how the agent works)
              k candidates on the DOMAIN dimension      (what a practitioner knows)
  -> probe:    roll each candidate out once
  -> compose:  k independent compositions of a final harness
  -> probe:    roll each final out once
  -> select:   one blind choice among the k finals
  -> reflect:  one transferable lesson, and the record of what each edit did
  -> store:    the adopted harness, its tree, and the lesson, in the domain library
```

Two rules hold throughout, and they are the reason the method is safe to run unattended:

1. **A harness is not an improvement because a model said so.** Every candidate is rolled out
   and the executions are compared. An edit whose rollout shows nothing is not adopted.
2. **The budget identity is checked, not assumed.** Every mode spends exactly `R = 4k`
   rollouts and `P = 3k` improvement stages, and the ledger refuses to close otherwise. A
   duplicate label fails the identity too, because a repeated label means two stages wrote
   the same run id and one silently overwrote the other.

---

## 2. The two recursion modes

| Mode | Token | Shape | Stages | Rollouts |
|---|---|---|---|---|
| Parallel | `agg` | width | `2k` proposes + `k` compositions = `3k` | `k` base + `2k` candidates + `k` finals = `4k` |
| Sequential | `seq` | depth | `k` rounds of (2 proposes + 1 composition) = `3k` | `k` base + `k` × (2 candidates + 1 checkpoint) = `4k` |

The parallel mode draws `2k` candidates independently from the same evidence, then composes `k`
finals independently. The sequential mode nests: each round edits the *previous checkpoint*,
not the original harness, and the previous checkpoint's own rollout is the round's on-policy
evidence. In the sequential mode `KEEP_BASE` means "leave this checkpoint unchanged", never
"reset to the original".

At `k = 1` the two modes are the same procedure, so the gap between them is a **noise floor**,
not a result. `phoenix_harness::report::render` says so in its output.

---

## 3. What is in the port

| Reference module | Phoenix module | Notes |
|---|---|---|
| `core/tree.py` | `crates/plugins/learning/phoenix-harness/src/tree.rs` | The editable surface: read, validate, write, diff, diversity. The omitted-is-inherited edit contract is preserved. |
| `core/prompts.py` | `crates/plugins/learning/phoenix-harness/src/prompts.rs` | Both prompt packs (`adapt` and `tts`), with the same wording. |
| `core/context.py` | `crates/plugins/learning/phoenix-harness/src/context.rs` | The evidence tree, the answer-key tripwire and the grader-verdict tripwire. |
| `core/spec.py` | `crates/plugins/learning/phoenix-harness/src/spec.rs` | The benchmark seam: `BenchSpec`, `BenchPrompts`, `ChannelSpec`, `RunView`, `Score`, the two traits. |
| `core/ledger.py` | `crates/plugins/learning/phoenix-harness/src/ledger.rs` | `R = 4k`, `P = 3k`, the duplicate-label check. |
| `core/library.py` | `crates/plugins/learning/phoenix-harness/src/library.rs` | The per-domain experience library and its `INDEX.md`. |
| `core/recursion.py` | `crates/plugins/learning/phoenix-harness/src/recursion.rs` | `run_parallel` and `run_sequential`, the stage retry, the tree acceptance. |
| `core/selection.py` | `crates/plugins/learning/phoenix-harness/src/selection.rs` | The blind selection, the deterministic id shuffle, the reflection, the rendered evidence. |
| `core/judge.py` | `crates/plugins/learning/phoenix-harness/src/judge.rs` | Measurement after the selection committed. A judge failure is `None`, never a zero. |
| `core/report.py`, `core/schedule.py` | `crates/plugins/learning/phoenix-harness/src/report.rs` | The namespace, the seeded stream order, the drivers, the summary, the resume. |
| `core/proposer.py` | `crates/plugins/learning/phoenix-harness/src/proposer.rs` | The improving session, the audit trail, the content-addressed cache, and all three channels: `PhoenixProposer`, `ClaudeCliProposer`, `OpenCodeProposer`. |
| `substrate/` | `crates/plugins/learning/phoenix-harness/src/substrate/` | Three substrates: `PhoenixSubstrate`, `OpenCodeSubstrate` (three install modes, the bun argv, the permission fence, the event renderer), `CodexSubstrate` (the `codex_root` mode, the `codex exec` argv, the thread-item renderer). |
| `preflight.py`, `cli/check.py` | `crates/hosts/phoenix-cli/src/harness.rs` | `phoenix harness check` -- the readiness probe, before any model call. |
| `benchmarks/tasks.py` | `crates/plugins/learning/phoenix-harness/src/benchmarks.rs` | Task discovery for JobBench, LAB and WorkBuddy, and the train/test split. |
| — | `crates/plugins/learning/phoenix-harness/src/benchmark.rs` | The file-based benchmark: tasks from JSON, a base harness from a directory. |
| — | `crates/plugins/learning/phoenix-harness/src/service.rs` | The service the CLI and the API share. |

### The adapter seam, in full

The upstream's `BenchmarkAdapter` has thirteen hooks. All of them are here, each with a
default that is correct for a benchmark whose deliverable is a single text artefact, so a
small adapter only overrides what it actually has:

| hook | what it is |
|---|---|
| `spec`, `substrate`, `tasks`, `domain_of`, `task_prompt`, `base_harness` | the cell's shape |
| `prompts_for` | a task-specific prompt profile, for a benchmark whose tasks differ in shape |
| `task_files` | the source material the work is done against |
| `execute`, `execute_many` | one rollout, or several natively batched |
| `delivered`, `trajectory`, `deliverable_text` | what a rollout produced |
| `deliverable_files`, `deliverable_listing` | the artefacts as a set, and their names alone |
| `deliverable_assets`, `deliverable_images` | the rendered evidence the chooser opens |
| `artifacts_intact` | whether a run's artefacts are still the ones that were scored |
| `validate_tree`, `score`, `reference_domain_order`, `preflight` | the benchmark's own rules |

---

## 4. The substrates and the channels

The method is framework-agnostic: the *harness* is the thing being optimised, and the
substrate is the framework the solver runs under. Three substrates and three channels are
implemented.

| substrate | surface | install modes | runtime |
|---|---|---|---|
| `phoenix` | the Phoenix surface | `phoenix_native` | the Phoenix agent runtime, through the model router, the tool registry and the SQLite store |
| `oc` | the OpenCode surface | `workspace_agents_md`, `home_dir_jinja`, `workspace_config` | the OpenCode CLI, run from source through bun |
| `cx` | the Codex surface | `codex_root` | the `codex` CLI |

| channel | how the improving session runs |
|---|---|
| `phoenix` | the Phoenix model router and tool registry, in an isolated session workspace |
| `claude_cli` | the `claude` binary, with the mission on stdin and the reply in its JSON envelope |
| `opencode` | the OpenCode CLI, with the mission in `MISSION.md` and the reply in `output/answer.md` |

The install modes are **not interchangeable**: they are different delivery channels for the
always-on text, and changing the one a benchmark uses moves that benchmark's baseline. The
`home_dir_jinja` mode composes the always-on text and the component index into one Jinja
template and enforces the render contract before the run: exactly one `{{ instruction }}`
placeholder, at the very end, and no other brace pair anywhere -- the container agent renders
it with `StrictUndefined`, so a literal placeholder would inject the task twice and any other
brace pair kills the job before the trial starts.

Every substrate renders its own event stream into the **shared trajectory grammar**
(`[ACTION]`, `[OBSERVATION]`, `[ASSISTANT]`, `[ERROR]`), so the evidence a proposer reads is
the same shape whichever framework produced it.

### The Phoenix surface

The Phoenix surface is the first-class one. Its always-on text is the same set the agent
runtime already uses:

| path | what it is | when it is in context |
|---|---|---|
| `systemprompt.md` | role and procedure | ALWAYS ON |
| `guardrails.md` | standing rules | ALWAYS ON |
| `LongTermMEMORY.md` | durable domain facts | ALWAYS ON |
| `tool_descriptions/tool_guidance.md` | how to use the tools | ALWAYS ON |
| `skills/<name>/SKILL.md` | a reusable workflow | loaded on demand |
| `sub_agents/<name>/AGENT.md` | a delegated subagent | runs in its own context |
| `scripts/<name>.py` | a deterministic helper | run on demand |
| `phoenix-hooks.json` | lifecycle hooks | fire inside the tool loop |

`phoenix-hooks.json` is a **native** Phoenix artifact, not a Claude-Code copy: it holds a list
of `phoenix_hooks::HookConfig` values, and it deserialises into them directly. The hook
events are Phoenix's own (`pre_tool_use`, `post_tool_use`, `post_turn`, `pre_model_request`,
`post_model_request`), and the substrate installs the parsed hooks into the tool registry's
policy, so a harness that adds a hook actually changes the runtime's behaviour.

The OpenCode and Codex surfaces are carried because the method was defined against them, and
they are now backed by their own substrates: the OpenCode surface by the bun-run CLI contract
and the Codex surface by the `codex exec` flag contract, each with its own trajectory renderer.

### The validation rules

A tree is refused — and the proposal is retried once, then inherited — when any of these
holds:

- the always-on text is over the cap (`24_000` characters for Phoenix);
- the always-on text is empty (Phoenix's always-on file is the only one, so an empty one is a
  harness that does not exist);
- a skill has no `description:` in its frontmatter, or its `name:` does not match its
  directory, or it is never named in the always-on text;
- a sub-agent has no `description:`, or no `mode: subagent` where the framework requires it;
- a script a skill or an always-on file invokes does not ship with the harness;
- a script does not compile;
- the hooks file does not satisfy its schema;
- the tree, or any file in it, carries a grader-verdict marker.

The auto-trigger rule is preserved: a skill that is not named in the always-on text gets a
narrow trigger line, unless that line would push the body over the cap.

---

## 5. The evidence a proposer reads

The evidence is served as **files**, and the mission is a short pointer to them, so nothing is
truncated to fit a prompt:

```text
context/task.md                  the task as the agent received it
context/rollouts/<label>.md      full trajectory -- no prompt-budget truncation
context/deliverables/<label>.md  the artefact, via the benchmark's own extractor
context/harness/<rel>            the component tree being edited
context/library/INDEX.md         earlier tasks in this domain, and their full harnesses
context/pool/<label>/            a candidate's harness, its diff, its rollout, its product
context/decisions/<label>.md     the decisions the earlier stages reached
context/source/                  the material the work was done from
```

The two tripwires are preserved and are load-time refusals, not warnings:

- `assert_no_leak_paths` refuses a context that would carry a benchmark-declared answer-key
  path.
- `assert_no_grader_verdicts` refuses a context (or a harness tree) that carries the grader's
  own output, by file name and by content.

Both messages say: *find the read path that produced it*, rather than widening the marker list.

---

## 6. The two surfaces a user touches

### The command line

```text
phoenix harness check    --tasks harness/tasks.json --base harness/base
phoenix harness run      --task <id> --k 2 --modes agg,seq
phoenix harness run      --task <id> --substrate oc --channel claude_cli
phoenix harness sweep    --k 2 --modes agg
phoenix harness tasks    --benchmark jb --dataset-root vendor/datasets
phoenix harness report
phoenix harness library  --domain legal --mode agg
phoenix harness validate --base harness/base
phoenix harness config
phoenix harness demo
```

A run needs a **task file**, a **base harness directory** and a model.

`--substrate` picks the solver framework (`phoenix`, `oc`, `cx`) and `--channel` picks how the
improving session runs (`phoenix`, `claude_cli`, `opencode`). Both default to `phoenix` and
both are validated at load time.

`phoenix harness check` is the readiness probe: it reads the task file, validates the base
harness against the surface, checks the model access **without calling it**, and checks the
substrate and channel runtimes. It is the command to run before a real run, because
everything it reports would otherwise fail *after* a model call.

A broken `phoenix.toml` is **reported**, not silently defaulted: a harnessing run spends
real money, and a typo that quietly fell back to the defaults would run against the wrong
base harness, in the wrong directory, with the wrong model.

`phoenix harness demo` runs the whole loop against a simulated rollout: no model, no
network, nothing spent. It is how the wiring is checked.

`phoenix harness tasks` lists a benchmark's tasks and their domains from a dataset
repository, and applies a train/test split. The same discovery feeds a **run**: `--benchmark jb`
turns the dataset into the task set, so a discovered benchmark can be harnessed without
copying its task list into a JSON file.

The task file is a JSON list of tasks, or an object with a `tasks` key:

```json
[
  {
    "id": "legal/task-1",
    "domain": "legal",
    "prompt": "Review the agreement and report what is missing.",
    "source": "harness/sources/legal/task-1"
  }
]
```

The base harness directory is a tree on the editable surface. The smallest one that works is
a single `systemprompt.md`.

### The HTTP API

```text
GET /api/harness/config
GET /api/harness/runs?task_id=&mode=&limit=
GET /api/harness/runs/{run_id}
GET /api/harness/runs/{run_id}/selections
GET /api/harness/lessons?domain=&mode=
```

The routes are read-mostly on purpose. A harnessing run spends real money on real model calls,
so it is started from the command line, where the cost bound (`R = 4k`, `P = 3k`) is visible
before it starts. What the HTTP surface offers is the *record*.

---

## 7. Persistence

`migrations/0034_harness.sql` adds three tables:

| table | holds |
|---|---|
| `harness_runs` | one row per (task, mode): the namespace, the status, the budget ledger, the mode record |
| `harness_selections` | one row per selection: the chosen label, the reason, the experience |
| `harness_lessons` | one row per (domain, mode, task): the cue, the lesson, the evidence, the confidence |

The **harness tree itself is not in the database.** A harness is a tree of files; a row is the
wrong shape for it. The database holds the record of *which* tree was adopted and *why*, and
the tree lives under the run directory, where a reader can open it.

The repository is `crates/phoenix-storage/src/harness.rs`, and the run record is written by
`HarnessService::persist` after every task -- so the API's `/api/harness/*` routes serve the
runs the CLI actually made, not an empty table. The chain is verified end to end: a CLI run
writes the rows, and `GET /api/harness/runs`, `.../selections` and `/api/harness/lessons`
serve them.

The **harness tree itself is not in the database.** A harness is a tree of files; a row is the
wrong shape for it. The database holds the record of *which* tree was adopted and *why*, and
the tree lives under the run directory, where a reader can open it. The lesson row carries
the adopted tree as JSON, so a reader who has only the database still sees what was adopted.

---

## 8. Configuration

```toml
[harness]
k = 1
modes = ["agg"]
proposer_model = ""
selector_model = ""
seed = 0
tag = ""
split = "all"
runs_dir = "runs/harness"
library_dir = "runs/harness/library"
base_harness_dir = "harness/base"
tasks_file = "harness/tasks.json"
max_steps = 24
session_timeout_secs = 3600
always_on_max = 24000
```

The bounds are validated at load time, like the evolution subsystem's: an unbounded harnessing
run is refused before it can spend anything.

---

## 9. What is *not* ported, and why

| Reference | Status | Why |
|---|---|---|
| The JobBench, LAB and WorkBuddy **runners** | not ported | They are third-party code, in three third-party repositories, under their own licences. The upstream ships them as `third_party/` with patches applied -- it does not own them either. What **is** ported is everything around them: the task discovery (`benchmarks.rs`), the split handling, the prompt profiles, the seam they plug into, and the judges. An adapter that implements `BenchmarkAdapter` can drive a dataset the user has. |
| The upstream's `benchmarks/{jobbench,lab,workbuddy}.py` adapters | partly ported | Their portable half -- task discovery, domains, the prompt profile, the deliverable extraction and the judge shape -- is here, and the discovery feeds a run directly. Their runner-specific half is not, because it is the third-party code above. |
| The `claude_cli` and `opencode` proposer channels | ported | Both are implemented: `ClaudeCliProposer` and `OpenCodeProposer`, with the upstream's argv, environment and reply contracts. |
| The OpenCode and Codex **substrates** | ported | `OpenCodeSubstrate` and `CodexSubstrate`, with their install modes, their CLI contracts and their trajectory renderers. |
| The reference's `runmark.py` trial markers | ported in part | The harness fingerprint is ported (`report::harness_fingerprint`), and the resume path checks it before reusing a cached selection. The reference's on-disk completion markers are not, because Phoenix's runs are recorded in SQLite instead. |
| The reference's `demo.py` | ported | `phoenix harness demo` runs the whole loop against a simulated rollout. The end-to-end test in `crates/plugins/learning/phoenix-harness/tests/end_to_end.rs` exercises the same loop deterministically. |
| The reference's `bridge.py` (a Vertex AI Responses endpoint for Codex) | not ported | It is a deployment convenience for one specific cloud setup, not part of the method. Phoenix's own provider layer covers the same ground. |

---

## 9a. Resume

A task that already completed for every requested mode is **not** run again. The cached
`summary.json` is read, and the selection is reused only when it can still be verified:

- the run directory still exists and still holds its deliverable;
- the artefacts are intact (`artifacts_intact`);
- the adopted harness is still on disk;
- the harness fingerprint still matches the one recorded at selection time.

A selection that cannot be verified is **not** reused -- it is re-made. The library is
replayed from the cached selection, so the next task in the domain still sees the lesson.

This matters because a sweep is expensive: an interrupted sweep is restartable, and the part
that already finished is not paid for twice.

---

## 10. Evidence

The port is covered by 79 tests, all passing:

- 72 unit tests inside the crate, covering the tree rules, the prompt packs, the ledger
  identity, the evidence layout, the leak tripwires, the id shuffle, the library, the surface
  specifications, the three substrates, the three channels, the benchmark discovery and the
  settings.
- 7 end-to-end tests in `crates/plugins/learning/phoenix-harness/tests/end_to_end.rs`, which run the whole
  method against a deterministic adapter: the base rollouts, the candidates, the compositions,
  the blind selection, the reflection, the library write, and the resume. The adapter's
  scoring is **harness-dependent** on purpose — a harness that carries the `doc_review`
  skill produces a complete deliverable and one that does not produces a partial one — so
  the test checks that the loop actually rewards a better harness rather than merely running.

Run them with:

```text
cargo test -p phoenix-harness
```

---

## 11. Attribution

The upstream project is [google-research/harness2](https://github.com/google-research/harness2),
Copyright 2026 Google LLC, licensed under the Apache License 2.0. The licence text is retained
at [`licenses/Apache-2.0-Harness2.txt`](../licenses/Apache-2.0-Harness2.txt) and the
attribution is recorded in [`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md).
