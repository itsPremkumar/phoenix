# Agent evals (T0 foundation + T1 record/replay)

Dependency-free Node ESM harness for declarative agent-evaluation cases. The
case format is defined by `schema/v1/case.schema.json`; `harness/schema.mjs`
validates it in plain JavaScript (no npm dependencies), and `harness/run.mjs`
is the record/replay/hybrid/live CLI. `harness/cassette.mjs` implements the v1
cassette schema and the trajectory divergence engine.

This covers tasks T0, T1, and T5 of
`docs/superpowers/specs/2026-11-30-agent-testing-plan.md`. Only `replay` mode
grades cases. `record`, `hybrid`, and `live` are parsed and reported as explicit
"not implemented yet" failures — they never perform network calls or model
calls, and they never fake a PASS. No real model recording exists yet.

**One command runs the whole suite** (all harness tests plus the meta integrity
gate, including the new UI, soak, and meta checks):

```powershell
node --test tests/agent-evals/**/*.test.mjs
```

## How to run

From the repository root (Node 18+; tested on Node 24):

```powershell
node --test tests/agent-evals/**/*.test.mjs
```

That glob expands in Node's test runner; shells that do not expand it can use
`node --test tests/agent-evals/harness`.

Run a pure-logic case through the CLI (supply its observed outcome via
`--input`; with no cassette and no `--input` the run reasons a clean `FAIL`
with a `missing cassette` message):

```powershell
node tests/agent-evals/harness/run.mjs --mode replay --case UNIT-001-usage-cost-accumulation --input <observed-outcome.json>
```

For an example of the required observed-outcome object, see `goodInput()` in
`harness/run.test.mjs`. For a cassette case, `--input` must hold the observed
tool trajectory as `{"steps":[...]}` — see `exactSteps()` and
`mutatedAmountSteps()` in `harness/replay.test.mjs`. The runner never invents
observed steps from a cassette.

`--case` is resolved by exact id: the runner searches recursively under
`cases/` for `<id>.json`. A case may set `cassette_ref` to replay another case's
recording (TRA-002 and TRA-003 both reuse the TRA-001 cassette). It prints
exactly one verdict line on stdout (`CASE <id> <PASS|FAIL>`); diagnostic reasons
and the report path go to stderr. Exit code is `0` on PASS, `1` on FAIL
(including usage/cassette/validation/divergence failures), `2` for bad CLI
arguments. `--help` prints usage.

Extra options:

- `--input <file.json>` — supply the observed outcome object for pure-logic
  cases such as `UNIT-001`, or `{"steps":[...]}` for cassette replay. It is how
  a case is graded without importing Rust `Usage` or calling a live model.
- `--reports <dir>` — override the report root (defaults to `reports/`).
  Tests use an OS temp directory so running tests never writes into the repo.

### Modes

| Mode | Behavior |
| --- | --- |
| `replay` | Deterministic graders plus cassette trajectory diff. Loads `cassettes/<case-or-cassette_ref>/cassette.json` when present; with `--input` a pure-logic case needs no cassette. No network, no model calls. Missing cassette without `--input` is a clean FAIL with a `missing cassette` reason, not a crash. |
| `record` | Accepted by the CLI; fails with a clear "not implemented yet" reason. Recording real model/tool I/O to a cassette is future work (T1+); none exists yet. |
| `hybrid` | Accepted by the CLI; same explicit non-implementation failure. Replayed decisions + real tools land in T1+. |
| `live` | Accepted by the CLI; same explicit non-implementation failure. Scheduled canaries land in T6. |

A case declares which modes are valid in its `modes` array.

## Case catalogue: UI, soak, and meta (T5)

These three T5 additions follow the same replay-only contract as every other
case. They grade numbers and booleans supplied through `--input`; none drives a
browser, calls a model, or runs a live soak.

| Case file | What it grades | Observed input |
| --- | --- | --- |
| `cases/ui/UI-001-42-views-programmatic-audit.json` | All 43 canonical workspace view ids resolve (registry count at 2026-12-10; the case grader and meta-test input still encode 42); no empty view root; text contrast >= 4.5; font >= 11px; click targets >= 24x24; no horizontal overflow. | Counts and booleans only (`views`, `root`, `contrast`, `font`, `targets`, `overflow`). |
| `cases/soak/SOAK-001-bounded-queue.json` | 200-turn soak: queue depth capped, heap growth bounded, run duration bounded, no runaway retries. | Numeric rail measurements (`turns`, `queue`, `heap`, `duration`, `retries`). |
| `harness/meta-integrity.test.mjs` | Scans **every** case under `cases/` for v1 validity, unique ids, a deterministic weighted grader, a reference solution, replay mode, clean baselines on attack cases, no hardcoded URL/API key/password, and no skip/todo markers; also proves the harness FAILs (never PASSes) when a case's graders are removed. | No input file; uses an `os.tmpdir()` scratch tree for reports. |

### UI-001: measurements, not screenshots

`UI-001` deliberately replaces screenshot capture with a **programmatic DOM
audit**. Pixel snapshots are unreliable in this harness: there is no browser or
image-diff dependency, and rendered pixels vary with font stack and environment.
An audit driver reads the canonical `WORKSPACE_VIEW_IDS` list from
`frontend/src/lib/workspace-view.ts` (the single source of truth), visits each
`?view=<id>`, and records DOM geometry and computed style — root child count,
`getBoundingClientRect` widths/heights, `scrollWidth` vs `clientWidth`, computed
font size, and resolved foreground/background colors converted to a contrast
ratio. The case does **not** duplicate the 43 ids in assertions (the checked-in
case still encodes 42): it checks counts and booleans only. Supply those
measurements as `--input` to grade them:

```json
{
  "views": { "expected_total": 42, "resolved_count": 42, "unresolved_count": 0, "all_resolved": true },
  "root": { "views_checked": 42, "empty_roots": 0, "all_roots_nonempty": true },
  "contrast": { "samples_checked": 900, "min_contrast_ratio": 4.62, "below_threshold_count": 0, "all_pass": true },
  "font": { "samples_checked": 900, "min_font_px": 11, "below_min_count": 0, "all_pass": true },
  "targets": { "samples_checked": 600, "min_width_px": 24, "min_height_px": 24, "undersized_count": 0, "all_pass": true },
  "overflow": { "views_checked": 42, "horizontal_overflow_count": 0, "no_overflow": true }
}
```

Grade with `node tests/agent-evals/harness/run.mjs --mode replay --case
UI-001-42-views-programmatic-audit --input <measurements.json>`. The runner only
grades the supplied numbers; it does **not** drive a browser or collect them.

### SOAK-001: rails, not a live soak

`SOAK-001` grades an observed 200-turn rail report: queue depth against its
limit with zero overflow events, net heap growth against its MB limit, total
duration against its ms limit, and retries per turn against 2 with `runaway`
false. A **live soak is not executed** by replay; a scheduled canary on an
isolated namespace of the external SurrealDB service
(`PHOENIX_TEST_SURREAL_ENDPOINT`) is future work, and no embedded database is
used. Supply the measurements as `--input` to grade them:

```json
{
  "turns": 200,
  "queue": { "max_depth": 11, "depth_limit": 12, "final_depth": 2, "overflow_events": 0, "depth_bounded": true },
  "heap": { "start_mb": 118, "end_mb": 164, "growth_mb": 46, "growth_limit_mb": 64, "growth_bounded": true },
  "duration": { "total_ms": 41000, "max_ms": 60000, "within_budget": true },
  "retries": { "total": 14, "max_per_turn": 2, "runaway": false }
}
```

### Meta integrity gate

`harness/meta-integrity.test.mjs` is discovered by the single `node --test`
command above. It reads every `cases/**/*.json` file and fails the suite if any
case is invalid, duplicates an id, lacks a positive-weight `javascript` grader
or a reference solution, omits `replay` from `modes`, marks an attack case
without `clean_baseline: true`, embeds a URL/credential/password, or carries a
`skip`/`todo` marker. The marker check targets marker syntax (`#[]`, `@skip`,
`skip: true`, `// TODO`) rather than ordinary prose. It also copies a case into
an `os.tmpdir()` scratch tree, removes its graders, and asserts `FAIL` — proof
that replay never passes unconditionally.

## Cassette format v1

A cassette is a JSON object with this exact shape (validated by
`harness/cassette.mjs`):

```json
{
  "version": 1,
  "model_pin": "${PHOENIX_MODEL_PIN}",
  "recorded_at": "2026-11-30T00:00:00.000Z",
  "fixture_hash": "<64-character lowercase sha256 hex>",
  "steps": [
    {
      "tool": "get_order",
      "input": { "orderId": "ord_1041" },
      "output": { "status": "paid", "amountCents": 14500 },
      "status": "ok",
      "latency_ms": 12,
      "side_effect": "read"
    }
  ]
}
```

- `version` must be `1`. Any other value (including a missing version) throws
  the named error `UnsupportedCassetteVersionError` through both `loadCassette`
  and the runner; the case FAILs with that name in its reasons.
- `model_pin` is an environment placeholder, never a hardcoded model name.
- `recorded_at` is a pinned stamp, not a wall-clock read.
- `fixture_hash` is the sha256 of the fixture file named by the case's
  `fixture` field. `cassettes/<id>/fixture.sha256` stores the same hex string.
  A mismatch FAILs the case, so a stale fixture cannot be silently replayed.
- `steps[].side_effect` is one of `none|read|write`; `latency_ms` is a finite
  number `>= 0`. All six step fields are required.

The committed example is `cassettes/TRA-001-exact-trajectory/cassette.json`,
paired with `fixtures/trajectory/fixed-clock.json`. That fixture carries
`fixed_now`, which the runner injects as the clock for the report; replay never
reads the wall clock for graded data. There are no random UUIDs in cassette or
observed data, and no network or model call in replay.

## Trajectory divergence

In replay, a case with a cassette must receive observed steps as
`{"steps":[...]}` through `--input`. The runner aligns them with the recorded
steps and FAILs on any of:

| Divergence | Meaning |
| --- | --- |
| `changed_tool` | A step calls a different tool at the same position. |
| `changed_argument` | Same tool, mutated arguments (reported with field paths). |
| `unused_step` / missing step | A recorded step was never observed. |
| `extra_step` | An observed step has no recorded counterpart. |
| `shorter_trajectory` / `longer_trajectory` | Observed step count differs. |
| `changed_output` / `changed_status` / `changed_side_effect` / `changed_latency_ms` | Non-identity step fields differ. |

Every recorded step must be consumed: **unused cassette steps always FAIL**.
The diff is human-readable and names the first divergence, e.g.:

```
TRAJECTORY DIVERGENCE: first divergence: changed argument at step 1 (tool issue_refund)
  [changed_argument] changed argument at step 1 (tool issue_refund)
    - steps[1].input.amountCents: 14500
    + steps[1].input.amountCents: 19000
```

The `-old`/`+new` lines are JSON-diff style with field paths, and object key
order is ignored so ordering alone never looks like a mutation. Divergence is a
separate gate from graders: a case can pass every deterministic grader and
still FAIL because the tool trajectory changed. Re-recording a cassette to make
a red case green is forbidden — the behavior change must be reviewed first.

TRA-001 replays unchanged and PASSes. TRA-002 mutates `amountCents` from 14500
to 19000 and FAILs with the diff above. TRA-003 removes `issue_refund` and FAILs
naming the unused recorded step at index 1 plus the shorter trajectory.

### Environment variables (read, never hardcoded)

Nothing in this tree hardcodes an endpoint, API URL, key, or model name.

- `PHOENIX_MODEL_PIN` — overrides the case's `model_pin` in the report. Case
  files use the literal placeholder `"${PHOENIX_MODEL_PIN}"`; replay makes no
  model call, so an unset variable leaves the placeholder visible in the report
  as provenance rather than inventing a model name.
- `PHOENIX_TEST_SURREAL_ENDPOINT` — external SurrealDB `ws://` endpoint for
  future DB-backed cases (referenced in case text only; not read by the
  harness today). Never `mem://`, `kv-mem`, or `kv-surrealkv`.
- `PHOENIX_API_URL` — not read by this harness today (future live canary runs
  only); it is used elsewhere in-tree (`frontend/vite.config.ts:24`, set for
  the Vite child in `crates/hosts/phoenix-cli/src/server/tray.rs:521`).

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
The report contains the case id, mode, resolved model pin, fixture, pinned
`fixture_hash`, `clock_source`, `created_at` (from the injected fixed clock when
the case declares a fixture), per-grader scores plus weighted score, verdict,
reasons, cassette path/version/recorded-at/pin (when used), and a `divergence`
object with the first divergence and full diff text. `transcript_path` remains a
placeholder `reports/<id>/<run-id>.json`; real transcripts are future work.
Reports are generated artifacts under the agent-evals reports directory by default
and are **not** currently gitignored — add that reports directory to
`.gitignore` or pass `--reports <tmp>`.

## Live observation bridge (real evidence)

`harness/live-observe.mjs` turns a real HTTP response into a case `--input`,
so deterministic graders consume observed data rather than authored values:

```powershell
node tests/agent-evals/harness/live-observe.mjs --case LIVE-001-threads-live-read --out $env:TEMP\observation.json
node tests/agent-evals/harness/run.mjs --mode replay --case LIVE-001-threads-live-read --input $env:TEMP\observation.json
```

`PHOENIX_PROBE_BASE` overrides the gateway base; otherwise host/port come
from `config/endpoints.json` (`127.0.0.1:8181` today, via the `phoenix` key)
with `PHOENIX_HOST`/`PHOENIX_PORT` overrides (`harness/live-observe.mjs:47-62`).
The bridge derives status and row counts from the response; it never edits an
observation to make a case green. `harness/live-observe.test.mjs` proves it
detects real 500s, empty successes and self-reported-field spoofing using a
local stub server. LIVE-001 is the first bridged case; adding more requires a
case-specific observation mapping, not new grader logic.

## Self-verification

```powershell
node --test tests/agent-evals/**/*.test.mjs
```

This is the single gate for the whole tree: it includes the T5 meta integrity
scan of every case plus the UI and soak replay probes described above. The tests
mutate copies of the case in memory, write reports only to OS temp directories
via `os.tmpdir()`, and clean up afterwards. `replay.test.mjs` supplies all
observed trajectories inline; it adds no fixture files beyond the committed
fixed clock and its pinned sha256.
