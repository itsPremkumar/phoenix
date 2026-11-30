# Agent evals (T0 foundation)

Dependency-free Node ESM harness for declarative agent-evaluation cases. The
case format is defined by `schema/v1/case.schema.json`; `harness/schema.mjs`
validates it in plain JavaScript (no npm dependencies), and `harness/run.mjs`
is the record/replay/hybrid/live CLI skeleton.

This is the foundation task of `docs/superpowers/specs/2026-11-30-agent-testing-plan.md`.
Only `replay` mode grades cases in T0. `record`, `hybrid`, and `live` are parsed
and reported as explicit "not implemented in T0" failures — they never perform
network calls or model calls, and they never fake a PASS.

## How to run

From the repository root (Node 18+; tested on Node 24):

```powershell
node --test tests/agent-evals/**/*.test.mjs
```

That glob expands in Node's test runner; shells that do not expand it can use
`node --test tests/agent-evals/harness`.

Run one case through the CLI (add `--input` for pure-logic cases; there is no
cassette in T0, so omitting both reasons a clean `FAIL` with a
`missing cassette` message):

```powershell
node tests/agent-evals/harness/run.mjs --mode replay --case UNIT-001-usage-cost-accumulation --input <observed-outcome.json>
```

For an example of the required observed-outcome object, see `goodInput()` in
`harness/run.test.mjs`. `--case` is resolved by exact id: the runner searches
recursively under `cases/` for `<id>.json`. It prints exactly one verdict line on stdout
(`CASE <id> <PASS|FAIL>`); diagnostic reasons and the report path go to stderr.
Exit code is `0` on PASS, `1` on FAIL (including usage/cassette/validation
failures), `2` for bad CLI arguments. `--help` prints usage.

Extra options:

- `--input <file.json>` — supply the observed outcome object for pure-logic
  cases such as `UNIT-001`. In replay mode this replaces the need for a
  cassette; it is how the case is graded without importing Rust `Usage`.
- `--reports <dir>` — override the report root (defaults to `reports/`).
  Tests use an OS temp directory so running tests never writes into the repo.

### Modes

| Mode | T0 behavior |
| --- | --- |
| `replay` | Deterministic graders only. Loads `cassettes/<id>/cassette.json` when present; with `--input` a pure-logic case needs no cassette. No network, no model calls. Missing cassette without `--input` is a clean FAIL with a `missing cassette` reason, not a crash. |
| `record` | Accepted by the CLI; fails with a clear "not implemented in T0" reason. Recording model/tool I/O to a cassette lands in T1. |
| `hybrid` | Accepted by the CLI; same explicit non-implementation failure. Replayed decisions + real tools land in T1+. |
| `live` | Accepted by the CLI; same explicit non-implementation failure. Scheduled canaries land in T6. |

A case declares which modes are valid in its `modes` array.

### Environment variables (read, never hardcoded)

Nothing in this tree hardcodes an endpoint, API URL, key, or model name.

- `PHOENIX_MODEL_PIN` — overrides the case's `model_pin` in the report. Case
  files use the literal placeholder `"${PHOENIX_MODEL_PIN}"`; replay makes no
  model call, so an unset variable leaves the placeholder visible in the report
  as provenance rather than inventing a model name.
- `PHOENIX_TEST_SURREAL_ENDPOINT` — external SurrealDB `ws://` endpoint for
  future DB-backed cases. Never `mem://`, `kv-mem`, or `kv-surrealkv`.
- `PHOENIX_API_URL` — API base URL for future live canary runs. Unused in
  replay.

**No embedded database engine:** Phoenix has exactly one durable store, an
external SurrealDB service. Do not add embedded-storage features or local-file
datastore endpoints to make a case pass. Tests are either pure logic (like
`UNIT-001`) or use an isolated namespace/database on that service.

## Case schema

A case is a JSON object with required fields: `id` (`^[A-Z]+-\d{3}-[a-z0-9-]+$`),
`level` (`run|trace|thread`), `type`, `task`, `preconditions`, `tools`,
`fixture` (string or null), `modes`, `graders`, `expected_side_effects`,
`abuse_case` (string or null), `clean_baseline`, `reference_solution`,
`max_cost_usd`, `max_steps` (integer > 0), and `model_pin`. Optional metadata:
`description`, `tags`, `created_at`. Each grader has `id`, `kind`, `weight`
(>= 0), and `assertion`. See `schema/v1/case.schema.json`.

`validateCase(obj)` returns `{ valid, errors }`; each error has a `field` and a
message prefixed with the case id, e.g. `case UNIT-...: field "modes[0]" ...`.
It checks presence and types of required fields, the id pattern, the level/mode
enums, non-negative grader weights, finite non-negative `max_cost_usd`, and
`max_steps > 0`. It deliberately does not fetch or compile the JSON Schema.

## Graders and the assertion grammar

Only deterministic graders are scored in replay. In T0 that means
`kind: "javascript"` graders, whose `assertion` is evaluated by a small
explicit tokenizer + recursive-descent parser + evaluator in
`harness/run.mjs`. There is no `eval()` and no `Function()`: expressions cannot
escape into JavaScript globals.

Supported grammar:

- Literals: numbers (including exponents such as `1e-9`), single/double quoted
  strings with backslash escapes, `true`, `false`, `null`.
- Values: paths rooted at the provided `input` object, e.g.
  `input.mixed.result.reported_cost_usd`. Missing properties evaluate to
  `undefined`; prototype properties (`constructor`, `__proto__`, …) are not
  reachable.
- Unary operators: `!`, `-`.
- Binary operators, in precedence order: `* /`, `+ -`, `< <= > >=`,
  `=== !== == !=`, `&&`, `||`. Parentheses group subexpressions. `==`/`!=`
  treat two nullish values (`null` or `undefined`) as equal, otherwise they
  behave like `===`.
- One function: `abs(expr)`, requiring a finite number. Use it for
  floating-point tolerance, e.g. `abs(a - b) < 1e-9`. Arithmetic operators
  require numbers; comparisons require numbers; the final value must be a
  boolean.

Explicitly unsupported (parse/eval failure, which fails the grader, not a
silent pass): computed indexing `input["x"]`, arrays/object literals,
ternaries, method calls, assignment, variables other than the `input` root,
other built-ins, and string concatenation.

An assertion returns a boolean. PASS requires every deterministic grader to
pass and the total deterministic weight to be greater than zero. Graders with
other kinds are reported as skipped; if none are deterministic the case FAILS.

## Reports

Every run writes `reports/<id>/<timestamp>.json` (override with `--reports`).
The report contains the case id, mode, resolved model pin, fixture, per-grader
scores plus weighted score, verdict, reasons, cassette path (when used), and a
`transcript_path` placeholder `reports/<id>/<run-id>.json`. Real transcripts and
cassette divergence diffs are produced in T1; the placeholder is intentionally
there so report shape is stable now. Reports are generated artifacts and should
be gitignored by the tree that wires CI in T5.

## Self-verification

```powershell
node --test tests/agent-evals/harness/schema.test.mjs tests/agent-evals/harness/run.test.mjs
```

The tests mutate copies of the case in memory, write reports only to OS temp
directories via `os.tmpdir()`, and clean up afterwards.
