# Recipes — the declarative workflow source

A **recipe** is a versioned, human-editable description of a repeatable agent job. It is
the *source* a workflow plan is generated from: Phoenix's workflow engine executes a plan
graph, and a recipe is the portable way to describe how to build and run one.

```yaml
title: Review the pull request
description: Finds correctness problems in a diff and reports them with evidence.

instructions: |
  ## Step 1: Read the diff
  Use `fs_read` and `fs_grep` to understand what changed.

  ## Step 2: Report the problems
  For each problem, name the file, the line and the reason.

parameters:
  - key: base
    input_type: string
    requirement: required
    description: The branch to compare against.

settings:
  model: claude-sonnet-4-20250514
  max_turns: 20

outputs:
  - path: reports/review.md
    description: The written review.

retry:
  max_retries: 2
  timeout_seconds: 30
  checks:
    - type: shell
      command: test -f reports/review.md
  on_failure: rm -f reports/review.md
```

## The layers

```text
   a recipe file (YAML)
          │
          ▼
   manifest::Recipe ──────── the on-disk schema
          │
          ▼
   template  ── validate ──►  a valid recipe, or a list of problems
          │                       (and a list of warnings)
          ▼
   params   ── resolve ────►  the parameter values
          │
          ▼
   plan::RecipePlan ───────  the plan graph: nodes and edges
          │
          ▼
   recipes::RecipeRunner ── the agent turns, the retries, the checks
```

## The schema

| Key | Meaning |
|---|---|
| `version` | The file format version. Defaults to `1.0.0`. |
| `title` | **Required.** The recipe's name. |
| `description` | **Required.** What the recipe does. |
| `instructions` | The task description handed to the agent. |
| `prompt` | A short kickoff prompt. At least one of `instructions`/`prompt` is required. |
| `steps` | The explicit steps of the workflow. Optional. |
| `parameters` | The parameters the recipe accepts. Optional. |
| `settings` | `provider`, `model`, `temperature`, `max_turns`. |
| `tools` | The tools the recipe may use. Empty means "inherit the caller's". |
| `agents` | The named bot profiles the recipe may delegate to. |
| `outputs` | The files the recipe asks the agent to write. |
| `extensions` | The MCP servers the recipe needs. |
| `response` | The structured response the recipe must produce, as a JSON Schema. |
| `sub_recipes` | The child recipes this recipe composes. |
| `retry` | The retry policy and the post-run success checks. |
| `author` | Who wrote it. |

`goose_provider` and `goose_model` are accepted as aliases for `provider` and `model`, so
a recipe written for the reference implementation loads here unchanged.

### Parameters

```yaml
parameters:
  - key: target          # the name used in `{{ target }}`
    input_type: string    # string | number | boolean | date | file | select
    requirement: required # required | optional | user_prompt
    description: What to analyse
    default: "src"        # optional and required parameters only
    options: [a, b]       # select parameters only
```

The rules are enforced, not documented and hoped for:

* An `optional` parameter **must** declare a default, because "optional" that fails at
  run time is not optional.
* A `file` parameter **must not** declare a default, because a default would silently pull
  in a file the author never chose. A `file` parameter's value is the file's *contents*.
* A parameter that the template never uses is refused, and a `{{ variable }}` with no
  declared parameter is refused. Either way the author and the template disagree.
* `recipe_dir` is reserved: it always resolves to the recipe's own directory and can
  never be overridden by a caller.

### Steps

A recipe may declare its steps outright:

```yaml
steps:
  - id: collect
    title: Collect the sources
    prompt: Gather the evidence.
  - id: verify
    title: Verify the claims
    prompt: Check each claim against its source.
    depends_on: [collect]
    role: reviewer
    acceptance: Every claim names a source.
```

Or it may write its steps as prose, and the planner splits them on `## Step …` headings.
Prose steps are sequential by nature, so each depends on the one before it.

Either way the result is a plan graph, and the graph is checked before anything runs:
unique ids, resolvable dependencies, no self-dependency, no duplicate edge, and **no
cycle** — a cyclic plan can never make progress, so it is refused rather than detected
later by an executor that stalls.

## The template engine

The engine is deliberately *not* a general-purpose template language. It supports exactly
what a recipe needs and nothing that could reach outside the recipe's own directory.

| Syntax | Meaning |
|---|---|
| `{{ name }}` | Substitute a parameter. |
| `{{ name \| upper \| default("n/a") }}` | Pipe through a fixed set of filters. |
| `{% if name %} … {% elif other %} … {% else %} … {% endif %}` | Conditional text. |
| `{% if name == "x" %}` | Comparisons, with `and`, `or` and `not`. |
| `{% for item in list %} … {% endfor %}` | Iterate a list. `loop.index`, `loop.index0`, `loop.first`, `loop.last`. |
| `{% include "partial.md" %}` | Splice in a file **from the recipe's own directory**. |
| `{% raw %} … {% endraw %}` | Emit template syntax verbatim. |

Two properties are load-bearing:

* **No code execution.** There is no expression evaluation a user can reach, and no way to
  name a path outside the recipe directory. An include is canonicalized on both sides and
  refused if it escapes; a symbolic link cannot smuggle a file out.
* **A missing variable is an error, not an empty string.** A recipe that refers to a
  parameter nobody declared would otherwise produce a prompt with a hole in it, and the
  agent would fill the hole with a guess.

The filters are `upper`, `lower`, `trim`, `capitalize`, `default`, `length`, `truncate`,
`indent`, `replace`, `join`, `first`, `last`, `int` and `string`. An unknown filter is an
error, not a silent empty.

### Sub-recipes

A step may name a child recipe. The child runs in **its own session**, so its turns, its
tool calls and its output are recorded separately from the parent's, and the child's output
is the step's output.

```yaml
steps:
  - id: gather
    sub_recipe: collect-sources

sub_recipes:
  - name: collect-sources
    path: ./collect-sources.yaml
    values:
      target: "{{ target }}"
```

The child's path is relative to the **parent recipe's own directory**, and the child's
directory becomes the child's base directory — so a child's own `{% include %}` resolves
against the child's directory, not the parent's. The nesting depth is capped at four, and a
step that names a child the recipe does not declare is refused at validation time rather
than failing halfway through a workflow.

The child's link back to the parent is recorded on the child's thread, so the lineage is
visible in the store.

### Retries and checks

```yaml
retry:
  max_retries: 2
  timeout_seconds: 30
  checks:
    - type: file_exists
      path: reports/review.md
    - type: file_contains
      path: reports/review.md
      text: "## Findings"
    - type: shell
      command: test -f reports/review.md
  on_failure: rm -f reports/review.md
```

A `file_exists` and a `file_contains` check need **no shell**, so they work in a
workspace where shell execution is disabled — which is the usual case, and the case where
"did the agent write the report?" is the only thing a recipe needs to know. A `shell`
check runs through the agent's tool registry, so the allowlist, the jail, the sandbox and
the output bounds all still apply; when the shell is not allowlisted the check *fails*, and
the reason says so and points at the shell-free checks.

### Resuming a run

A run's progress and its attempt counter live in the `recipe_runs` table, not in the
process. A run that was interrupted — by a crash, a restart or an operator — is therefore
*resumable*: the durable record says which steps finished, and a resume starts at the
first one that has not.

```powershell
phoenix recipe runs                 # the runs that are not in a terminal state
phoenix recipe resume <run-id>      # pick up where the run left off
```

A resume does not repeat a finished step, and a step that failed continues from the
attempt it reached — so a resume cannot turn a bounded retry policy into an unbounded one.

## Running a recipe

```powershell
phoenix recipe list
phoenix recipe show research-phoenix
phoenix recipe validate research-phoenix
phoenix recipe render research-phoenix --param focus=storage
phoenix recipe plan research-phoenix
phoenix recipe run research-phoenix --param focus=storage
```

The run is strict about what counts as success:

* A step runs as a **real agent turn**, through the same runtime the chat surface uses.
  A recipe does not get a privileged path.
* A step's success is decided by the recipe's **checks**, not by the model saying it is
  done. A check that cannot run is a *failure*, and the reason is recorded — a check that
  the shell allowlist refuses is a failed check, not a skipped one.
* A check runs through the agent's own tool registry, so the shell allowlist, the path
  jail, the process sandbox and the output bounds all still apply.
* A step that declares a structured response must produce output that satisfies the
  declared JSON Schema. Output that does not conform is a failure.
* A failed step is retried only as far as the retry policy allows, and the retry prompt
  tells the model what went wrong, so the second attempt is not a repeat of the first.
* The `on_failure` command runs between attempts, to reset state before the retry.

The steps of a layer run in parallel; a later layer waits for the one before it.

## Where recipes live

The search path is, in order:

1. The current directory.
2. Every directory in `$PHOENIX_RECIPE_PATH` (`;`-separated on Windows, `:` elsewhere).
3. `<config dir>/recipes` — the per-user library.
4. `<cwd>/.phoenix/recipes` — the workspace library.
5. `<cwd>/.agents/recipes` — the shared agent library.
6. `~/.agents/recipes` — the user's shared agent library.

A recipe file is read through a symlink-aware read: a symbolic link is refused, because a
recipe is *executed*, and a link that points outside the library would let a recipe read
an arbitrary file as its own directory.

## The HTTP surface

| Route | What it does |
|---|---|
| `GET /api/recipes` | List the recipes. `?all=true` includes the broken ones. |
| `GET /api/recipes/{name}` | One recipe, its validation report and its path. |
| `GET /api/recipes/{name}/validate` | The validation report on its own. |
| `GET /api/recipes/{name}/plan` | The compiled plan: the steps, the layers and the graph. |
| `GET /api/recipes/{name}/render` | The recipe with its parameters resolved. |
| `POST /api/recipes/{name}/run` | Run the recipe's steps as real agent turns. |
| `POST /api/recipes` | Save a recipe into `.phoenix/recipes`. |
| `GET /api/recipes/runs` | The recipe runs that are not in a terminal state. |
| `POST /api/recipes/runs/{run_id}/resume` | Resume an interrupted run. |

Parameters are passed as repeated query parameters (`?param=focus=storage`) on the read
routes, and as `{"param": ["focus=storage"]}` in the run body. The run body also accepts
`thread_id`; without it, a new thread is created. A run whose steps did not meet their
criteria answers `409` with the per-step outcome, not a `200` with a cheerful summary.

## What it deliberately does not do

* **It does not run a command by itself.** A recipe is data. A check's command runs
  through the agent's tool registry, under the same policy as any other shell call.
* **It does not widen permissions.** A recipe can name the tools it wants; it cannot
  grant itself one the operator did not enable.
* **It does not hide a failure.** A step that did not meet its criteria says so, and the
  run's exit code is non-zero.
