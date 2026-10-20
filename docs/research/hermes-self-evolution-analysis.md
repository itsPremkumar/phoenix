# Hermes Agent Self-Evolution research

Audit performed 2026-10-19 against the public repository at [NousResearch/hermes-agent-self-evolution](https://github.com/NousResearch/hermes-agent-self-evolution), fetched at commit `0a929e3aa20e15cf04dc7c28492a7d41a5139125`. The shallow checkout contained 30 tracked files across `evolution/`, `tests/`, `datasets/`, `reports/`, plus `README.md`, `PLAN.md`, `pyproject.toml`, and `generate_report.py`.

## Current Hermes Agent learning loop (latest upstream snapshot)

The full [NousResearch/hermes-agent](https://github.com/NousResearch/hermes-agent) repository was cloned at commit `6e9b3e3b8852f12bf965f888213470574b72803e` on 2026-10-19. Current documented self-improvement is broader than the standalone optimizer above: an in-session `skill_manage` tool writes procedural skills from reusable workflows and corrections; post-turn background review may persist durable memories or improve a skill; the curator tracks use and patch activity, protects pinned skills, transitions stale agent-created skills, and archives them recoverably. Current docs also describe a write-approval option that stages skill changes. The curator's LLM consolidation and full background review remain substantially more complex than a filesystem manager.

Phoenix now ports the bounded core that fits its existing Rust runtime: an agent-visible `skill_manage` tool creates valid SKILL.md files, performs hash-checked updates, records skill use, pins skills, archives/restores them, and runs an explicit stale-skill curation pass. It only manages Phoenix-owned user and workspace skill directories. Existing `phoenix evolve` remains a separate measured optimizer with explicit approval and promotion; the library manager does not silently promote evolutionary candidates. The curator is opt-in per invocation (`skill_manage` action `curate` or `phoenix skills curate`) rather than a background scheduler. Phoenix has not yet ported Hermes's post-turn review, staged write-approval queue, LLM-driven consolidation, usage provenance classification across bundled/hub skills, snapshots/ledger rollback, or idle scheduler.

## Implemented behavior versus roadmap

The README marks only Phase 1, **skill files**, as implemented. Tool-description evolution, system-prompt evolution, tool-code evolution, and the continuous monitor are explicitly planned. `evolution/tools`, `evolution/prompts`, `evolution/code`, and `evolution/monitor` contain only package initializers in the audited revision; these are not implemented optimizers.

The skill path reads a Hermes `SKILL.md`, accepts a golden dataset, synthetic cases generated through DSPy, or examples imported from Claude Code/Copilot/Hermes session formats, wraps the skill body in a DSPy `SkillModule`, and runs `dspy.GEPA` with a heuristic keyword-overlap metric. It falls back to `dspy.MIPROv2` when GEPA setup/compile raises. It then validates content size/structure, compares baseline and candidate on holdout examples, and saves artifacts/metrics. The repository README describes a PR/human-review workflow and plan discusses tests, benchmarks, caching and semantics, but the audited `evolve_skill.py` does not itself implement a Phoenix-style approval store, promotion transaction, background scheduler, reproducible registry, or rollback service. Its `ConstraintValidator.run_test_suite` runs a Python pytest command; it does not establish all the broader benchmark gates described in `PLAN.md`.

The source tree includes `dataset_builder.py`, `external_importers.py`, `fitness.py`, `constraints.py`, `config.py`, `skill_module.py`, `evolve_skill.py`, and four test modules (including a large importer test file). Dataset examples have train/validation/holdout splits. Fitness includes correctness, procedure-following, conciseness, and feedback; the optimizer metric is a cheap text-overlap heuristic, while an LLM judge exists separately. GEPA uses a reflective/evolutionary optimizer, but the project plan's additional candidate registry, PR builder, benchmark gate, monitoring, and deployment controls are not present as complete implementation modules in this revision.

The included six-page Phase 1 validation PDF is dated March 9, 2026. It reports an `arxiv` skill experiment using BootstrapFewShot with three training examples and two holdout examples, reporting average score 0.391 to 0.472 (+20.7%) and one example +39.5%. It also claims a 2,550+ test suite. These are historical report claims, not independently reproduced measurements; the current checked-out `evolve_skill.py` attempts GEPA first and falls back to MIPROv2, and the checked-in self-evolution repository contains only four test modules. The report and current source describe different optimizer paths, so its score should not be taken as evidence that the current GEPA path was verified.

## Architecture mapping to Phoenix

| Hermes concept | Phoenix implementation | Status / difference |
|---|---|---|
| Skill target (`SKILL.md`) | `phoenix-skills` discovery plus `phoenix-evolution` path validation | Implemented for skills only; tool/prompt/code targets remain planned. |
| DSPy SkillModule + GEPA | Bounded LLM reflection and candidate loop using `phoenix-models::ModelRouter` | Rust-native approximation. It is not DSPy or GEPA source and does not claim algorithmic equivalence. |
| Synthetic/golden/session examples | Explicit JSONL dataset with fixed train/validation/holdout labels | Golden/manual datasets supported; automatic synthetic generation and private-history mining are intentionally absent. |
| Fitness | LLM rubric judge; correctness/procedure/conciseness weighted 0.5/0.3/0.2 | Judge results are stochastic and are an estimate, not deterministic proof. |
| Candidate selection | Pareto frontier over train quality and token consumption; holdout regression gate | Selection is measured on a fixed dataset; no confidence interval/significance test yet. |
| Constraints | Byte cap, bounded growth, required frontmatter, immutable name/description, safe path checks | No code execution or full suite per text candidate. |
| Output / human review | SQLite records, `phoenix evolve approve`, then separate `promote` | No automatic promotion and no network PR creation. |
| Rollback | Pre-promotion contents retained in SQLite and `.phoenix/evolution/backups/` | Explicit rollback command with current-content hash check. |
| Session traces / session DB | None in the optimizer | Phoenix user history is never read by this feature. User-curated datasets are required. |
| Scheduler / UI / APIs | Foreground CLI run with Ctrl-C cancellation | Background scheduling, pause/resume, UI status events, and API routes remain gaps. |

| Full Hermes self-improvement capability | Phoenix implementation |
|---|---|
| `skill_manage` create and edit | `skill_manage` create and SHA-256-guarded full-file update; project and user roots only. |
| Skill use telemetry | `SkillLibrary::record_use` stores count and last-use timestamp in `.phoenix-skill-library.json`. |
| Curator pin/archive/restore | Supported; pinned skills cannot be archived and archives remain recoverable. |
| Staleness curation | `curate` archives eligible stale skills. Review with `phoenix skills list` first; only explicitly agent-managed/adopted skills qualify. |
| Background post-turn memory/skill review | Not ported. |
| Staged write approval, per-mutation ledger and whole-library snapshots | Not ported. |
| LLM consolidation and near-duplicate merging | Not ported. |

## Phoenix integration findings

Phoenix uses Rust 2021 and declares Rust 1.82. Skill discovery and `SKILL.md` parsing live in `crates/phoenix-skills`; model requests go through `phoenix-models::ModelRouter`; the CLI is `crates/phoenix-cli`; SQLite is the configured Phoenix database. The optimizer calls the same model router for candidate generation and task/judge calls. Evaluation currently treats a skill as system instructions for a model response; it does **not** run the full tool-enabled AgentRunner loop. This is a deliberate first integration limit and must be closed before claiming execution-level Phoenix benchmark parity.

## Dependency and licensing decisions

The reference repository declares MIT. Its required Python dependencies include DSPy, OpenAI, PyYAML, Click, and Rich; test extras are pytest/pytest-asyncio. Darwinian Evolver is an optional AGPL-3.0 external CLI and its planned code-evolution phase is not included here. Phoenix does not copy Hermes source or retain Python as a runtime dependency. The new crate uses existing Phoenix Rust crates and workspace dependencies; the project license is MIT. Reference URLs and ideas are attributed here; the implementation is independently expressed in Rust.

## Migration plan and current gaps

1. **Skill optimization (implemented):** add a Rust skill candidate workflow, fixed JSONL inputs, scoring, hard bounds, version records, explicit approval, promotion backup, and rollback.
2. **Execution integration (remaining):** run candidate skills through an isolated Phoenix agent/tool loop and capture structured traces, tool outcomes, retries, and task completion. Current evaluation is model-response-only.
3. **Dataset and evaluation quality (remaining):** add synthetic dataset generation, deterministic task-specific scorers, robust LLM judging, confidence estimates, repeated trials, validation-set tuning, and export formats.
4. **Operations (remaining):** move long runs into Phoenix's task scheduler with status, pause/resume, multi-worker isolation, spending controls per model price, and UI/API surfaces.
5. **Other target classes (planned):** tool descriptions and system-prompt sections require their own constrained schemas and evaluation harness. Code evolution is out of scope; never execute model-generated Rust in-process.

See [architecture](../architecture/self-evolution.md), [migration status](../implementation/self-evolution-migration.md), and [benchmark guide](../testing/self-evolution-benchmarks.md).
