# Phoenix self-evolution architecture

Phoenix currently evolves **skill instruction files only**. The Rust crate `phoenix-evolution` uses Phoenix's model router and configured SQLite database. Jobs run from the CLI and do not alter a live conversation.

Phoenix also exposes a runtime `skill_manage` tool for creating and maintaining agent-owned skills. Runtime skill use increments local library telemetry; the `phoenix skills` CLI lists, pins, archives, restores and curates stale skills. Skill writes require approval by default, can be staged for review, and use content hashes to reject stale updates. Archives are recoverable, and pinned or manually authored skills are excluded from automatic archival unless explicitly adopted. An optional background reviewer stages proposed procedural skills after successful turns; an optional curator runs on a configured interval. Both are disabled by default.

Manually authored skills are excluded from automated curation unless explicitly adopted with `phoenix skills adopt <name>` or `skill_manage` action `adopt`. The post-turn reviewer creates new-skill proposals only; it does not rewrite memories or consolidate an existing library. Bundled/hub provenance integration and whole-library mutation-ledger rollback are not included.

## Workflow

1. Resolve one skill within a user-selected skill root and hash its current `SKILL.md`.
2. Load a caller-supplied JSONL dataset. Every example has task text, an expected-behavior rubric, and a `train`, `validation`, or `holdout` split. At least one holdout example is required.
3. Score the baseline by running each task through an isolated Phoenix `AgentRunner` with a read-only workspace and the candidate skill, then ask the configured judge model to score correctness, procedure-following, and conciseness. Repeat each example to estimate variation.
4. Generate a bounded number of whole-file candidate mutations using train evidence. Holdout examples are excluded from the mutation prompt.
5. Reject malformed frontmatter, metadata changes, over-size files, excessive growth, unsafe paths, and provider/budget failures.
6. Score valid candidates against the same dataset. Maintain a Pareto frontier over train quality and consumed tokens; select a candidate only when its holdout confidence lower bound clears the baseline upper bound plus the configured improvement threshold.
7. Store run/candidate text, hashes, scores, feedback, model IDs, budgets, limits, status, and provenance in the configured Phoenix SQLite database. SQL triggers block candidate provenance edits and deletion; status and prior-content fields remain updateable for approval/promotion history.
8. Require `approve` then `promote`. Promotion checks the baseline hash to prevent stale overwrites, writes a backup, and replaces the file with recovery on failure. Rollback checks the promoted hash before restoring the pre-promotion content.

## Data flow

```mermaid
flowchart TD
  A[User-curated JSONL] --> B[Baseline skill response]
  B --> C[LLM rubric scores + feedback]
  C --> D[Reflective candidate generation]
  D --> E[Path, metadata, size, growth gates]
  E --> F[Same train and holdout examples]
  F --> G[Pareto and holdout regression selection]
  G --> H[SQLite candidate registry]
  H --> I[Explicit approval]
  I --> J[Backup and hash-checked promotion]
  J --> K[Rollback from immutable prior content]
```

## Safety and concurrency

Candidates are plain text and are never compiled or executed as Rust. Skill paths are canonicalized under the configured root, skill names must be one normal path component, and candidates must preserve parsed name and description. The default size ceiling is 15,000 bytes and growth is capped at 20%. Requests have per-call timeouts, an example cap, iteration/population bounds, a shared token/cost budget, a concurrency semaphore, and cancellation via Ctrl-C. Provider failure, malformed judge output, budget exhaustion, and cancellation fail the run and do not promote content. SQLite uses WAL and a busy timeout; candidate promotion is serialized by file replacement/hash checks, so concurrent candidates based on an old version fail as stale.

LLM outputs, prompts, evaluation examples, and judge results are untrusted. The judge is explicitly instructed to treat them as data. Private Phoenix conversations are not read. Users should only put approved material in the supplied dataset.

## Algorithm boundary

The loop is **GEPA-inspired**, not an implementation of DSPy GEPA. It performs evidence-guided text mutation, multiple candidates, iterative parent selection, Pareto filtering across quality and token use, and holdout-based selection. It does not implement GEPA's exact optimizer internals, full frontier/search policy, DSPy predictor/module abstractions, or fallback MIPROv2. No exact algorithm equivalence is claimed.

Task evaluation runs the full AgentRunner loop with Phoenix read-only skill and workspace tools, but disables shell, MCP, hooks, custom tools and memory retrieval. Scores therefore measure bounded end-to-end agent behavior, not behavior with arbitrary production integrations. Costs are enforced using provider-reported/estimated usage when available; when providers report no cost, the token budget remains the enforceable limit.
