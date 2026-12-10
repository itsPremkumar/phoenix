# AI Agent "Dreaming" / Sleep-Time Memory Consolidation — Research Compendium

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Collected 2026-11-29 from primary sources (Letta, Anthropic, Google Research, arXiv, vendor docs).
Companion to the local code analysis of this Phoenix repository (which implements its own version of the pattern).

---

## 1. What "dreaming" means in an AI agent

**Definition.** Dreaming is asynchronous, out-of-band maintenance of an agent's persistent memory. A background job runs while the agent is idle (or after N steps, or at context compaction), reads past session transcripts plus the existing memory store, and writes consolidated records that later sessions will read. The underlying foundation-model weights do not change in the token-space version of the pattern.

**What it is NOT** (four mechanisms are routinely confused):

| Mechanism | When it runs | What it changes |
|---|---|---|
| Retrieval | During a turn | Nothing stored — just selects records for the current task |
| Context compaction | During/after a turn | Shrinks the live conversation window |
| **Dreaming** | Between turns / idle / scheduled | **Rewrites the external memory store** |
| Training | Offline | Model weights |

There is no standard algorithm behind the word "dreaming"; it is an implementation pattern. A run may find nothing worth keeping.

The name comes from neuroscience: the hippocampus replays recent experiences during sleep and quiet rest, gradually distilling them into the neocortex. Agent logs/transcripts play the role of the raw experiences; the dream produces the distilled, integrated knowledge.

---

## 2. Origin: Sleep-time compute (Letta + UC Berkeley, 2025)

**Paper:** *Sleep-time Compute: Beyond Inference Scaling at Test-time*, arXiv:2504.13171, submitted 17 Apr 2025.
Authors: Kevin Lin, Charlie Snell, Yu Wang, Charles Packer, Sarah Wooders, Ion Stoica, Joseph E. Gonzalez.
Code/data: https://github.com/letta-ai/sleep-time-compute
Blog: https://www.letta.com/blog/sleep-time-compute

### Core idea
Test-time scaling (reasoning models like o1, R1, Claude 3.7) only uses reasoning while a user waits. Sleep-time compute argues agents should keep thinking during the vast idle periods: anticipate likely queries and precompute useful quantities, transforming **raw context → learned context**. At test time the agent has already thought about the material, so less additional reasoning is needed.

This **fundamentally requires stateful agents**: stateless models reset between interactions, so idle-time insights vanish. Persistent context is the bridge that carries sleep-time gains into future capability.

### Empirical results (from the abstract)
- ~**5× less test-time compute** for the same accuracy on Stateful GSM-Symbolic and Stateful AIME.
- Scaling sleep-time compute further raises accuracy by up to **13% (GSM-Symbolic)** and **18% (AIME)**.
- Multi-Query GSM-Symbolic (several related queries per context): amortizing sleep-time compute cuts average cost per query by **2.5×**.
- Efficacy correlates strongly with **predictability of the user query**.
- Includes a case study on a realistic software-engineering (SWE) task.

### Productization: MemGPT 2.0 / Letta 0.7.0
Creating a sleep-time-enabled agent actually creates **two agents**:
- **Primary agent** — talks to the user, calls custom tools, searches recall/archival memory. It deliberately does **not** have tools to edit its own core memory blocks.
- **Sleep-time agent** — owns the memory-edit tools; manages both the primary agent's in-context memory and its own. Runs asynchronously in the background.

Advantages over original MemGPT (where chat + memory management were bundled in one agent): lower latency, higher reliability (no mixing of memory ops and user tools), and continuous cleanup of messy incremental memory into clean, concise, detailed learned context.

Operational details:
- Memory writes are **"anytime"** — the primary agent can read updated memory while the sleep-time agent is still reasoning.
- Model-agnostic: primary and sleep-time agents can use different models. Recommended: fast/cheap primary (e.g. gpt-4o-mini), stronger/slower sleep-time agent (e.g. gpt-4.1 / Sonnet), since the latter is not latency-constrained.
- Triggered every N steps (docs default **5**), configurable via `sleeptime_agent_frequency`; higher frequency = more tokens but more chances to refine learned context.
- Also used for background document/data-source ingestion into memory.

---

## 3. How a modern dream runs (Letta docs)

Memory lives in **MemFS**, a git-backed filesystem owned by the agent and shared across all its conversations. Commands: `/init` (bootstrap memory), `/doctor` (audit drift/duplication/token usage), `/remember` (explicit teaching), `/memory` or `$MEMORY_DIR` (inspect), `/palace` (view memory), `/search` (message search).

**Dreaming** = background subagents review recent conversations, consolidate useful lessons and update memory without interrupting active work.

Configuration (CLI `/sleeptime`, app "Dream settings", or Agent SDK `dreaming` field):

```js
dreaming: {
  trigger: "step-count",        // "off" | "step-count" | "compaction-event"
  behavior: "auto-launch",      // "reminder" | "auto-launch" (creation only)
  stepCount: 25,
}
```

- `trigger`: after N completed agent steps, on context compaction, or never.
- `behavior`: remind the agent, or automatically launch a background dream subagent.
- Sessions may override `trigger` and `stepCount`, but not `behavior`.

**"Agent reviews before applying"** = a second background conversation reviews and revises proposed memory updates before they are applied. It costs more model tokens and **does not ask a human for approval** — a second agent agreeing is not the same as a person agreeing.

**Reorganize memory / defragmentation** = backs up the repository, then splits large files, merges duplicates and restructures the hierarchy. Cloud storage allowance: 5 MiB per memory repo on Free, 50 MiB on Pro.

Note (relevant on Windows): Letta Code docs state automatic client-side dreaming is disabled by default on native Windows even when `/sleeptime` settings enable it; manual `/dream` and `/reflect` still work. Opt in with `LETTA_ENABLE_WINDOWS_AUTO_REFLECTION=1`.

---

## 4. Vendor implementations compared

### 4.1 Letta
Background subagents edit Git-backed memory files. No human approval (optional second-agent review only). Provenance = git history of the edits; undo = restore from git history manually. Runs on step count or compaction.

### 4.2 GitHub Copilot Dreaming (public preview, eligible paid plans)
Writes to three places with different gates:
- **Copilot memories** — added/updated/deleted automatically, no per-change approval.
- **Checked-in instructions and skills** — proposed via **pull request**; nothing changes until a human merges.
- **Internal code review guidance** — updated without a PR.

Every run consumes AI credits; session syncing must be enabled. Turning Dreaming off stops future runs but does not undo previous changes, close open PRs or restore deleted memories. There is no undo for a run.

### 4.3 Mem0 Dream
Two mechanisms under one name:
- **Merge/supersede at write time** — always on for every plan. Duplicate facts merge; contradictions mark the older memory superseded.
- **Synthesis** — scheduled job finding cross-memory patterns; every 7 days on Pro, daily and configurable on Enterprise; needs ≥20 stored memories; enabling Dream does not process pre-existing memories; `immutable` memories are skipped.

Nothing is deleted. Merged memories are hidden by default; **superseded memories are still returned by default** unless the query sets `latest_only=true`. Synthesized memories link back to their source memories.

### 4.4 Anthropic — Dreams (Managed Agents, research preview, launched 6 May 2026)
API shape: asynchronous job, one existing memory store + 1–100 raw session transcripts, optional steering text, chosen model, beta header. States: `pending`, `running`, `completed`, `failed`, `canceled`. Runs minutes to hours; standard token billing. Not eligible for zero-data-retention or HIPAA.

Crucial architectural commitment: **the dream produces a new, separate memory store; the input store is never modified.** You can eval pre-dream vs post-dream and decide whether to promote the artifact or discard it — the dream is an experiment, not a commitment. Users can choose automatic promotion or human review. Framing: cross-agent memory that "stays high-signal."

Source: https://platform.claude.com/docs/en/managed-agents/dreams

### 4.5 OpenAI — Dreaming for ChatGPT (V3, 2 Jun 2026; V0 introduced Apr 2025)
Described as "a significantly more capable and compute-efficient memory architecture built on top of dreaming." A background process learns from many conversations and **synthesizes a single canonical memory state, rewritten in place** ("continually updated synthesis"). Aims at temporal supersession ("going to Singapore in July" → "went to Singapore in July 2026"). Summary updates roughly hourly; users can edit/hide individual entries and toggle back to legacy saved memories — but the toggle switches systems, it does **not** roll back a dream. The summary is explicitly partial; granular audit trail is reduced.

Sources: https://openai.com/index/chatgpt-memory-dreaming/ , https://help.openai.com/en/articles/8590148-memory-faq

### 4.6 Devin
Dreaming is a background session about once a day. Reviews recent sessions + existing memory; consolidates overlapping notes; removes transient/stale notes; adds missed lessons; reorganizes for retrieval. Source links and explicit preferences are preserved; first dream seeds memory from recent sessions. Personal memory (per user) is separate from shared Devin Bot memory. Memory and dreaming can be turned off independently. Source: https://docs.devin.ai/product-guides/memory

### 4.7 Codex
Updates local memories in the background once a chat has been idle long enough; `memories.consolidation_model` selects the consolidation model. Local memories off by default; the docs don't use the word "dreaming."

### 4.8 Comparison table (from Glen Labs, Nov 2026)

| | Letta | GitHub Copilot | Mem0 |
|---|---|---|---|
| Reads | Recent conversations + existing memory files | Synced sessions, memories, repo content, PR review feedback | New facts + existing memory records |
| Runs when | After N agent steps or on compaction | Background once enabled (no documented cadence) | Write-time merge/supersede; synthesis 7d Pro / daily Enterprise |
| Writes | Edits to Git-backed memory files | Memories, PRs for instructions/skills, internal review guidance | Merge/supersede flags + synthesized memories |
| Human approval | None (optional second agent) | PR merge for checked-in files only | None |
| Provenance | Git history | PR diff | Links synthesized → source memories; replaced → replacement |
| Undo | Manual git restore | Revert merged PR; no undo for a run | Nothing deleted; filters decide what search returns |

Source: https://tryglen.com/blog/agent-dreaming-memory-consolidation

---

## 5. What dreaming is empirically good for (Anthropic research, 6 Nov 2026)

Article: *The components of agent memory* — https://www.anthropic.com/research/components-of-agent-memory

Memory hierarchy: **transcripts** (searchable event log) → **memory notes** (written by the agent) → **memory representations** (wikis) → **injected context** (loaded every session).

Five demonstrated capabilities:

1. **Correct mistakes in memory.** In Pokémon Red, Claude incorrectly recorded that the PokéCenter was on the east side of Mt. Moon, walked off a one-way ledge three times and never reached Cerulean City. Dreaming checked the note against the transcript, corrected it, and the run reached Cerulean at action 1,935. Transcript = ground truth.

2. **Build new memory representations.** Using a ~350,000-file / ~420M-token internal corpus, Opus 5 agents built a linked wiki over 128 sessions. Wiki-only accuracy on 25 questions rose 13% → 48%; wiki + search rose 54% → 61%; search alone stayed 53%; ~20,000 tokens saved per question. Wiki grew from 103 pages/766 links to 222 pages/12,893 links. Caveat: on one LAB task the wiki grew larger than the source corpus and "effectively abstracted nothing."

3. **Promote notes into injected context.** Floating a note to the top means it is present every session — but costs tokens every session and an incorrect note propagates everywhere. Claude Code auto memory loads only the first 200 lines / 25 KB of `MEMORY.md` as an index.

4. **Focus memory on a goal.** On an acquisition task, multiple agents overwrote each other in a shared contract-terms table; only 41/57 graded facts survived. A reflection loop rewrote the wiki-building instructions (one agent per contract, verbatim quotes) and reached 57/57.

5. **Fill in gaps left by a session.** A second dream found nine links to a missing `escrow-agreement` page, repointed them to the existing `buyer-form-escrow-agreement` page and added three new pages. Wiki went 38 entries/225 links → 41 entries/278 links.

### Salience and model capability
- Sonnet 3.7 wrote 413 files / 225 folders / 977,930 characters while playing Pokémon and earned 1 badge; Fable 5 wrote 9 files + `global.md` / 43,406 characters and earned 4 badges. Opus 5.5 beat the game with a small, rewritten-as-it-goes memory folder.
- CL-Bench 1.0 database task (stateless → with memory): Opus 5.5 0.655 → 0.838; Sonnet 5.5 0.644 → 0.833; Opus 5 0.564 → 0.828; Opus 4.7 0.383 → 0.700; Sonnet 5 0.306 → 0.610; Sonnet 4.6 0.330 → 0.364.
- Over-prescribing rules hurts strong models: a "record only failures" rule cut Opus 5's memory gain by 0.234 and Opus 4.7's by 0.150. Simple guidance ("a memory folder is available") was enough for strong models.
- Open questions: when to create memory (in-session captures salience but distracts; dreaming is background but outputs aren't immediately available), how to keep memory current without checking everything (focus on likely-to-change information, tune cadence), and whether transcript search should be the foundation.

---

## 6. The central risk: iterated consolidation collapse

**Paper:** *Useful Memories Become Faulty When Continuously Updated by LLMs* (Dylan Zhang, UIUC, May 2026), arXiv:2605.12978.
Analysis: https://arize.com/blog/two-labs-started-dreaming-and-they-built-two-different-architectures

Findings:
- ARC-AGI: GPT-5.4 solves 19 problems at 100% accuracy; after streaming them through consolidation loops **with ground-truth answers available**, accuracy drops to **54%**. Trajectories were perfect; the **rewrite step** caused forgetting.
- ScienceWorld: peaks after ~20 updates, then falls below the no-memory baseline by step 100.
- WebShop: 0.64 with 8 examples → 0.20 with 128.
- ALFWorld: decay across Qwen 27B / 9B / 4B.

Three failure modes inside consolidation:
- **Misgrouping** — episodes from distinct classes merge into one entry.
- **Interference** — abstraction strips applicability conditions, so lessons generalize too broadly.
- **Overfit** — specific selectors are deleted as the input distribution narrows.

Key quote: *"Continuously updated textual memory is an iterated generative loop with no anchor… it is a sample — fluent, confident, and increasingly disconnected from what actually happened."*

**Episodic memory** (raw transcripts retained, retrieved at recall time) recovers nearly the entire gain that consolidation-based variants give up; **abstract-only** memory never beats the no-memory baseline.

**Architectural consequence:** Anthropic's preserve-the-input design allows A/B eval and rollback, constraining the iterated loop; OpenAI's in-place rewrite matches the shape the paper says fails and has no pre/post comparison surface. (No published data yet proves OpenAI's implementation actually degrades.)

**Practical rules if shipping dreaming:** preserve the input store; instrument every consolidation invocation and post-dream session; A/B compare with a measurable eval; plan to forget (selective forgetting, not just accumulation); treat consolidation as an experiment, not a commitment.

---

## 7. Learning to dream (Auto-Dreamer) and weight-space dreaming (Google)

### Auto-Dreamer — arXiv:2605.20616 (20 May 2026)
A learned offline consolidator inspired by complementary learning systems theory. Decouples fast per-session acquisition from slow cross-session consolidation. Given a selected working region of a typed memory bank, it treats the region as **read-only evidence**, performs bounded tool use to inspect entries and provenance-linked source trajectories, and synthesizes a fresh compact replacement set that supersedes the original region. Trained with **GRPO** using end-to-end agent performance as reward. Results: +7 points on ScienceWorld with an active memory bank 12× smaller than the strongest baseline; still leads on held-out ALFWorld and WebArena without retraining, using 6× less memory on ALFWorld.

### Google Sleep Framework — arXiv:2606.03979, blog 27 Oct 2026
The **weight-space** analogue (changes model parameters, not token memory). Two states:
- **Active (wake) phase** — process inputs, store temporary information in fast short-term memory.
- **Sleep phase** — pause new inputs, redirect computation to consolidation and self-improvement.

Two stages:
1. **Memory consolidation** (NREM analogy): parameter expansion via Mixture-of-Experts / Hope architecture, low-rank experts integrated into stable lower-frequency memory blocks; knowledge seeding (upward distillation) via Generalized Knowledge Distillation + RL-based Learning-to-Imitate (on-policy distillation + Levenshtein similarity reward); synaptic pruning resets high-frequency temporary parameters.
2. **Dreaming for self-improvement** (REM analogy): random expert selection in the MoE router to mix disparate domains; curated rehearsal generating synthetic "dreams" filtered by gradient-based data selection; RL refinement via supervised fine-tuning and downstream evaluation.

Reported: near-zero drop in continual translation; near-perfect long-context scaling to 10M tokens on BABILong (beating GPT-4 and Titans); SQuAD 48.9% single-task / 46.2% continued-pretraining; AIME/HMMT math scores 79.2%, 69.0%, 46.1%, outperforming SFT, GRPO and on-policy self-distillation.

### Intellectual precursor: Generative Agents (Stanford/Google, UIST 2023, arXiv:2304.03442)
Memory stream + retrieval + **reflection** + planning. Retrieval score = `α_recency·recency + α_importance·importance + α_relevance·relevance` (all α = 1). Reflections are higher-level abstractions generated when the sum of importance scores of recent events exceeds a threshold (150 in the paper, ~2–3 times/day), forming **reflection trees** whose leaves are base observations. This is the direct ancestor of the "reflection tree" step in sleep-time/cognition dream pipelines.

---

## 8. How this Phoenix repository maps to the ecosystem

The local project implements the same pattern in three layers (full code analysis was done previously):

| Local component | Role | Ecosystem counterpart |
|---|---|---|
| `phoenix-memory-cognition-engine/.../maintenance/dream.rs` | `run()` — graph fact extraction, reflection tree growth, community detection, forgetting sweep, profiles, skill promotion/retirement, hierarchy nodes → `DreamReport` | Generative Agents reflection trees; cognition-layer consolidation |
| `phoenix-memory-service/.../lifecycle_jobs/dreamer.rs` | `DreamPolicy` — cosine-similarity dedupe, stale-summary rebuild (`SUMMARY_STALENESS_FLOOR = 5`), forgetting; `DreamReport` | Mem0 merge/supersede at write time; selective forgetting |
| `phoenix-memory-letta/.../letta/dreaming.rs` | `DreamTrigger` (steps/compaction/scheduled/manual), `DreamSettings`, `DreamCounter::is_due`, `DreamState`, `ProposalState`, `DreamStore` (`start`/`finish`/`runs`/`propose`/`decide`), `dream_run` + `dream_proposal` tables | Letta `/sleeptime` dreaming with proposal workflow |

HTTP surface: `GET /api/letta/dreams`, `POST /api/letta/dreams/start`, `GET /api/letta/dreams/proposals`, `POST /api/letta/dreams/proposals/{proposal_id}/decide`, `POST /api/memory/dream`.

Config defaults (all **off by default**): `dreaming = false`, `[letta] enabled = false`, `[letta.dreaming] enabled = false`, `trigger = "steps"`, `interval_steps = 20`, `on_compaction = true`, `review_before_apply = true`, `max_proposals = 16`.

Notable: Phoenix's `review_before_apply` corresponds to Letta's "Agent reviews before applying" (a second agent pass, no human approval). However Phoenix exposes a `decide` API for proposals, so a human or supervisory process can approve/reject explicitly — closer to the Copilot PR / Anthropic promote-or-discard gate than to Letta's passive review.

**Best-practice checklist for this project** derived from the research:
1. Keep the pre-dream snapshot (Phoenix already keeps proposal + run records; check that source memory is preserved).
2. Instrument dreams with traces and run evals comparing pre- vs post-apply memory.
3. Verify that "forgotten"/superseded records are actually excluded from recall by default (cf. Mem0's `latest_only` trap).
4. Tune `interval_steps` / cadence against memory access frequency rather than a fixed number.
5. Make sure the review pass checks proposals against transcripts (ground truth), not just plausibility (cf. Pokémon Mt. Moon example).
6. Decide explicitly what gets forgotten — consolidation is additive by default.

---

## 9. Implementation status in this repository (2026-11-29)

The previously identified gaps were closed in a follow-up change:

| Gap | Now |
|---|---|
| `decide` did not write to memory | ✅ `DreamStore::apply_proposal` merges the lesson via `BlockStore::edit` as `Actor::Operator`, keeping a revision snapshot; rejected proposals cannot be applied |
| `/dreams/start` only wrote a `running` row | ✅ spawns a real background dream; accepts optional transcript lines |
| Manual approval gate | ✅ now fully automated by default: accepted proposals are applied immediately (`auto_apply`), with revision snapshots for rollback; `PHOENIX_DREAM_AUTO_APPLY=0` restores the gate |
| Compaction trigger not wired | ✅ compaction point calls `maybe_dream(..., Compaction)` |
| `review_before_apply` was dead config | ✅ second LLM pass accepts only grounded proposals with a verbatim transcript quote |
| No evidence/citations | ✅ `DreamProposal.evidence` and `reviewed`, persisted with `#[serde(default)]` |
| Dream prompt omitted block values | ✅ current values are included so duplicates and stale rules are visible |
| No dedicated dream model | ✅ `DreamSettings.dream_model` (env `PHOENIX_DREAM_MODEL`) with fallback to the live model |
| Counter lost on restart | ✅ persisted in SurrealDB `dream_state` table |
| `Revised` was a dead label | ✅ API `revised_value` / CLI `--value` write a replacement lesson |

Still out of scope: cron/scheduled trigger execution and a full pre/post eval harness.

Design: `docs/superpowers/specs/2026-11-29-dreaming-completion-design.md`
Plan: `docs/superpowers/plans/2026-11-29-complete-dreaming-feature.md`

## 10. Source list

- Letta, *Sleep-time Compute* (blog): https://www.letta.com/blog/sleep-time-compute
- Lin et al., *Sleep-time Compute: Beyond Inference Scaling at Test-time*, arXiv:2504.13171: https://arxiv.org/abs/2504.13171
- Letta Docs, *Memory & dreaming*: https://docs.letta.com/guides/agents/sleep-time-agents , https://docs.letta.com/agent-sdk/memory
- Letta Docs, *Sleep-time agents architecture*: https://docs.letta.com/guides/agents/architectures/sleeptime
- Letta Code README (Windows note): https://github.com/letta-ai/letta-code
- Anthropic, *The components of agent memory* (6 Nov 2026): https://www.anthropic.com/research/components-of-agent-memory
- Anthropic, Dreams docs: https://platform.claude.com/docs/en/managed-agents/dreams
- OpenAI, *Dreaming for ChatGPT*: https://openai.com/index/chatgpt-memory-dreaming/
- Arize, *Two labs started dreaming, and they built two different architectures*: https://arize.com/blog/two-labs-started-dreaming-and-they-built-two-different-architectures
- Zhang, *Useful Memories Become Faulty When Continuously Updated by LLMs*, arXiv:2605.12978: https://arxiv.org/abs/2605.12978
- Glen Labs, *Agent dreaming for memory*: https://tryglen.com/blog/agent-dreaming-memory-consolidation
- Devin docs, *Memory and Dreaming*: https://docs.devin.ai/product-guides/memory
- Auto-Dreamer, arXiv:2605.20616: https://arxiv.org/abs/2605.20616
- Google Research, *The sleep framework* (27 Oct 2026): https://research.google/blog/the-sleep-framework-a-new-way-for-llms-to-retain-knowledge-in-continual-learning/ , paper https://arxiv.org/abs/2606.03979
- Park et al., *Generative Agents: Interactive Simulacra of Human Behavior* (UIST 2023): https://arxiv.org/abs/2304.03442
- Letta, *Memory Models: Towards Agents That Learn* (25 Jun 2026): https://www.letta.com/blog/towards-agents-that-learn
