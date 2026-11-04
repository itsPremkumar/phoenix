# ADR-010: Self-evolution as a native Phoenix subsystem

- Status: accepted
- Date: 2026-10-20
- Scope: `crates/plugins/learning/phoenix-evolution`, the `[evolution]` configuration section, the
  `/api/evolution` routes, the `phoenix evolution` commands, and migration
  `0023_self_evolution.sql`

## Context

The Hermes Agent Self-Evolution project (MIT, © 2026 Nous Research) shows that an agent's
own instructions can be improved by a reflective loop, and that the improvement must be
*measured* rather than asserted. Its implementation is a Python script that drives DSPy's
GEPA optimiser over a `SKILL.md` file, writes the result to disk and stops.

Three questions had to be answered before any of that could exist in Phoenix.

1. **Does Phoenix need a new Python runtime?** No. The reference's plumbing is DSPy, a
   Python test suite and a filesystem; its *algorithm* is a population, a reflection, an
   evaluation and a selection. Phoenix already has a provider abstraction, a skill format, a
   storage layer and a configuration system, so the algorithm can be reimplemented directly
   against them. The reference's research is in
   `docs/research/hermes-self-evolution-analysis.md`.
2. **What is in scope?** The reference implements phase 1 (skill files) and *plans* phases 2
   (tool descriptions), 3 (system prompt), 4 (tool code) and 5 (a continuous loop). Phoenix
   implements phases 1, 2, 3 and 5. Phase 4 is out of scope, for the licensing and safety
   reasons in the analysis.
3. **How does an agent's own instructions get changed without an agent rewriting its own
   rules?** Through a measured comparison, a constraint validator, an explicit approval and
   a version history.

## Decision

### 1. A native crate, not a wrapper and not a separate project

`crates/plugins/learning/phoenix-evolution` is a workspace member that depends on `phoenix-models`,
`phoenix-skills`, `phoenix-storage`, `phoenix-core` and `phoenix-config`. It calls
`ModelRouter` for every model interaction, so it inherits the configured cloud and local
models, the circuit breaker, the retry path and the usage accounting. It reads and writes
through Phoenix's own `Store`. It introduces **no new third-party dependency**: the crate
uses only what the workspace already depended on.

The thirteen responsibilities the task suggested became thirteen *submodules of one crate*
rather than thirteen crates, because they are only ever used together and Phoenix's
convention is a crate per subsystem.

### 2. The workflow is in the crate; the front ends are thin

`EvolutionService` owns the operations: start, approve, promote, roll back. The HTTP routes
and the `phoenix evolution` commands are two front ends to the same service. That is what
guarantees the two cannot disagree about what a promotion requires — a class of bug that is
easy to introduce when the gate lives in a route handler.

### 3. A candidate is text, and is never executed

The crate contains no process execution, no shell invocation, no dynamic loading and no
interpreter. A candidate is a string that is compared, scored and stored. This is why the
reference's phase 4 — letting a tool rewrite the agent's implementation code — was not
ported: it is AGPL v3, it would require executing generated code, and it would compete with
`phoenix-apply-patch`.

### 4. A candidate is not an improvement because a model said so

The generator is asked to explain itself and the explanation is recorded, but the
explanation is never evidence. The only evidence is the score on the same holdout split the
baseline was measured on. A candidate that ties the baseline is not an improvement. A
candidate that scores lower is a regression.

### 5. Constraints are checked before the candidate is scored

A policy violation never costs a provider call. The size cap, the growth cap, the
frontmatter structure, the security policy and the capability-grant policy are all checked
on the text, before the evaluation. The reference relies on the target repository's test
suite to catch a hostile rewrite; Phoenix has no such suite, so the safety properties are
checked directly.

### 6. Nothing goes live without a decision, and the previous version is kept

`require_approval` defaults to `true`. Automatic promotion, if the operator turns it off, is
permitted only for a `tool_description` target: a skill or a prompt changes what the agent
does, so it always needs a human decision. Every promotion writes a new version row and
leaves the previous one in place, so a promotion is reversible.

### 7. Private conversation history is off by default

The reference mines transcripts freely. Phoenix treats private conversation history as
sensitive data: the `session_history` dataset source is refused unless
`allow_session_history = true` is set explicitly.

### 8. No claim of GEPA equivalence

Phoenix does not depend on GEPA. The reflective loop, the population, the version tracking,
the reflection, the evaluation-based selection, the Pareto front, the budgets and the
experiment history are all reproduced. GEPA's exact algorithm, its Pareto-aware candidate
merging and its MIPROv2 fallback are not, and the analysis says so explicitly. A claim of
equivalence would need a differential test against the upstream library, which does not
exist.

## Consequences

**Positive.**

- Phoenix can now measure one of its own artifacts against a fixed dataset and keep a
  rewrite only when it measurably wins.
- The measurement is reproducible: a deterministic judge, a deterministic split and a stable
  tie-break.
- Nothing reaches production without a decision, and every promotion can be undone.
- The history survives a restart, so a run can be audited and reproduced.
- The upstream licence review is clean: MIT throughout, no new dependency.

**Negative.**

- The evaluation is a proxy. Without a provider it scores the artifact's own text against
  the rubric, not the agent's behaviour.
- A synthetic dataset is derived from the artifact, so it detects regressions well and
  improvements poorly. Demonstrating an improvement needs a golden dataset.
- The session-history source has a guard and a switch but no miner.
- A provider-backed run is not reproducible, so a benchmark that has to be compared across
  weeks needs the deterministic judge.

**Neutral.**

- The subsystem is inert until a run is launched. Nothing in the agent's normal path calls
  it, and no existing Phoenix route, type or table was changed.

## Alternatives considered

| Alternative | Why not |
| --- | --- |
| Embed the reference's Python implementation | It would make Python a core runtime, which ADR-001 rules out, and it would duplicate Phoenix's provider, storage and configuration layers. |
| Port the DSPy/GEPA libraries | Python dependencies in a Rust workspace. The algorithm is small enough to reimplement, and the reference's own licence review would still have to be repeated for every DSPy dependency. |
| Thirteen separate crates | Thirteen compilation units for code that is only used together. Phoenix's convention is a crate per subsystem. |
| Put the gate in the route handler | The CLI and the API would then apply different rules. The gate lives in the service. |
| Let the subsystem write the skill file directly | A subsystem that rewrites a file the agent reads can break the agent. The version table is the record of what was approved; applying it is an explicit operator step. |
| Allow automatic promotion for skills | A skill changes what the agent does. The blast radius is too large for a default-on gate. |
