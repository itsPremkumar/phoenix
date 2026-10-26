# Phoenix Harness v2 — the most advanced recursive-harnessing plan

Reference: Google Research, [Harness²](https://github.com/google-research/harness2)
([arXiv 2610.14224](https://arxiv.org/abs/2610.14224)). Its local checkout lives at
`harness2-reference/`. Phase 1 (commit `9911531`) closed every parity gap. Phase 2 — this
plan, implemented on the same branch — goes **beyond** the published method.

## Where the published method is deliberately weak

Harness² is a research scaffold. Four of its own design choices leave measured quality on
the table:

| # | Google Harness² behaviour | The weakness it admits |
|---|---|---|
| 1 | Every candidate harness is rolled out **exactly once** | The experience prompt has to *ask the model to prefer `confounded`* — a single rollout cannot separate a good edit from a lucky one. Selection over one lucky rollouts is best-of-1. |
| 2 | The blind selector sees every delivered final | It burns a full session on candidates a `grep` could have rejected: empty sections, placeholder markers, 40-byte deliverables. |
| 3 | `diversity()` is **measured and then ignored** | The paper's own appendix calls candidate collapse the failure mode; the code records `mean_line_jaccard` and does nothing when the population collapses to one body. |
| 4 | The library admits **any complete lesson, forever** | A lesson adopted on task 1 and later measured as a regression on task 5 is never revisited — the library can only ever grow wronger. |

## Phase 2 — five mechanisms beyond the paper

Each maps to a named result in the literature, and each is implemented in this crate.

### 1. Probe replication (variance-reduced contrastive evidence)
**Research:** best-of-N with verifiers and process reward models
([DeepMind PRMs](https://www.reddit.com/r/singularity/comments/1g15sbr/google_deepmind_rewarding_progress_scaling),
[RoBoN routed online BoN](https://openreview.net/forum?id=H3N6zBj60L)) show selection
quality collapses when each candidate carries a single noisy outcome; replication is the
cheapest variance reducer.

**Implemented:** `probes` (default 1 = the paper's budget). Each candidate and each final
is rolled `probes` times under distinct run ids; the replicate views merge (delivered if
*any* replicate delivered, spend summed, trajectory from the first delivering replicate).
The budget identity generalises: `R = k + 3k·probes`, `P = 3k` — at `probes = 1` it is
byte-identical to the paper's `R = 4k, P = 3k`, and the ledger asserts the generalised
identity.

### 2. Deterministic screens before the blind selector
**Research:** verifier-guided selection — cheap process checks before the expensive
outcome judge ([efficient verifiers for agentic tool use](https://openreview.net/pdf/92e8df7808fe6345fb0c099ff63c9fdf84979d14.pdf);
[inference-time reward modelling](https://arxiv.org/html/2503.05188v2)).

**Implemented:** `selection::screen_pool` runs free, deterministic gates over the finals'
deliverables before ids are assigned: an empty body, a body under 200 characters (unless
`state_deliverable`), and placeholder density (`TODO`/`FIXME`/`<placeholder>`/`lorem` in
>40% of lines) each drop a candidate, recorded in the selection record as `screened`.
The chooser never sees a candidate a regex could have rejected.

### 3. Population collapse guard
**Research:** GEPA's Pareto-frontier search explicitly *samples from the frontier* to keep
exploration alive ([GEPA, Agrawal et al. 2025](https://arxiv.org/abs/2507.19457) — beats
GRPO by ~10% with 35× fewer rollouts). Harness² only writes the number down.

**Implemented:** after the parallel mode composes its finals, a mean line-Jaccard above
`0.98` marks the mode record `collapsed: true` and names the identical trees in the
summary, so a sweep that stopped exploring is visible in the report instead of silently
folding k draws into one.

### 4. Spend cap between phases
**Research:** test-time-compute budgeting — sequential reward-guided methods need a hard
ceiling ([limits of test-time compute](https://openreview.net/forum?id=LptCWUvaP9)).

**Implemented:** `max_usd` (per task). Before each phase — candidate propose, candidate
probe, compose, final probe — the recursion checks the ledger's spend against the cap; an
exhausted budget falls the remaining stages back to the current harness with a
`spend cap` stage error and flags the mode record `capped: true`. The task still completes
with whatever phases were affordable; nothing is half-recorded.

### 5. Score-gated memory retention
**Research:** ExpeL keeps insights that separate successes from failures
([ExpeL, Zhao et al.](https://arxiv.org/abs/2308.10144)); Voyager curates the skill
library; Reflexion discards unhelpful reflections
([Reflexion](https://aiamastery.substack.com/p/lesson-33-implementing-self-correction)).
Harness² keeps every complete lesson forever.

**Implemented:** `HarnessService::judge()` now closes the loop. When a task's adopted
harness was later graded **below its own base rollouts**, the adopted entry is removed
from that domain's library (`library.forget`) and the regression is recorded on the
selection record, so the next task in the domain does not inherit a measured regression.
`INDEX.md` is also rebuilt with a confidence ordering (high → medium → low, cue lines
first), so retrieval reads the strongest lessons first.

## Deliberately deferred (designed, not built)

- **Refine round (TextGrad/Reflexion-style second pass).** One extra propose stage seeded
  with the adopted harness + the distilled lesson + the selection `why`, rolled once and
  offered to the selector next to the adopted tree. Requires identity accounting for
  `R = 4k + 1` and a selector-side comparison prompt; designed, deferred until the probe
  machinery above has soaked in real runs.
- **Live progress surface.** Per-stage rows in storage + a `/api/harness/progress`
  stream. The read-only HTTP surface already exists; the writer side is the missing half.
- **Per-benchmark judges for jb/lab/wb.** The model rubric judge covers criteria-carrying
  file benchmarks; the three upstream datasets deserve their own graders, which are
  benchmark-adapter work, not method work.

## Sources

- [Harness² (Google Research)](https://github.com/google-research/harness2) ·
  [paper](https://arxiv.org/abs/2610.14224)
- [GEPA: Reflective Prompt Evolution](https://arxiv.org/abs/2507.19457) ·
  [code](https://github.com/gepa-ai/gepa)
- [ExpeL: LLM Agents Are Experiential Learners](https://arxiv.org/abs/2308.10144) ·
  [code](https://github.com/LeapLabTHU/ExpeL)
- [TextGrad (Stanford HAI)](https://hai.stanford.edu/news/textgrad-autograd-text)
- [Self-Refine (NeurIPS 2023)](https://neurips.cc/virtual/2023/poster/71632)
- [RoBoN: routed online best-of-n](https://openreview.net/forum?id=H3N6zBj60L) ·
  [inference-time reward modelling](https://arxiv.org/html/2503.05188v2) ·
  [limits of test-time compute](https://openreview.net/forum?id=LptCWUvaP9) ·
  [efficient verifiers for agentic tool use](https://openreview.net/pdf/92e8df7808fe6345fb0c099ff63c9fdf84979d14.pdf)
