# The Proactive Agent, as Phoenix implements it

**Crate:** `crates/plugins/proactive/phoenix-proactive` · **Branch:** `feature/proactive-advanced` · **Date:** 2026-11-02
**Companion research:** `.research/proactive-ai-agent-research.md` (state-of-the-art survey with citations, accessed 2026-11-02)

This document is what `crates/plugins/proactive/phoenix-proactive/src/lib.rs` points to when it says the design is
"written down in `docs/PROACTIVE_AGENT.md`". It explains what the engine does, why each layer
exists, which research it borrows from, and how to operate it.

---

## 1. The one rule

> **Proactivity means initiating justified work without a new prompt — not maximizing autonomous
> activity.** Producing `NO_ACTION_NEEDED` is a first-class, deliberate outcome
> (`TickReport::no_action_needed`), and the engine is proud of it.

An agent that answers when it is asked is a program. This crate is the part of Phoenix that acts
without being asked — carefully, observably, and always inside bounds the operator set before the
fact.

## 2. The six layers (one tick of the loop)

Each layer exists because the one after it is expensive or irreversible.

| # | Layer | Module | Cost | What it answers |
|---|---|---|---|---|
| 1 | **Signals** | `signal`, `trigger` | free | What happened? Where may it come from, and what may its cards propose? |
| 2 | **Policy gate** | `policy` | free (deterministic) | May the user hear about this *at all*? |
| 3 | **Judgment** | `judgment` | heuristic free / model budgeted | What does this deserve: ignore, note, suggest, ask, or act? |
| 4 | **Arbitration** | `arbitration`, `attention`, `predict` | free (deterministic) | Of everything allowed, what is worth the attention budget *right now*? |
| 5 | **Delivery** | `engine`, `inbox` | one card | What does the user see, with what evidence, under what reversibility tier? |
| 6 | **Learning** | `feedback`, `insight`, `routine`, `anomaly`, `trust` | free / sleep-time | What did this tick teach us, and what should the agent believe now? |

### 2.1 Signals — a closed vocabulary (blueprint T01–T32)

`SignalKind` is closed and coarse on purpose: the detail lives in `Signal.detail`; the kind is the
category a proactive decision can be made about. The original run-lifecycle kinds are joined by ten
trigger-driven kinds mapped from the blueprint's trigger families (`docs/Phoenix_Proactive_AI_System_Blueprint.md` §2.1):
`deadline_approaching` (T01), `resource_threshold` (T08), `anomaly_detected` (T09),
`goal_discrepancy` (T16), `prediction_ready` (T17), `security_alert` (T29), `data_stale` (T30),
`heartbeat_missed` (T03/T07), `external_webhook` (T13), `human_response_arrived` (T26).

`TriggerFamily` enumerates all 32 families. **Structural capability binding** (the AWS
signal-activated-agent pattern): a `TriggerRegistration` declares, at author time, which
`ProposalKind`s judgments derived from that trigger may carry; the engine enforces the binding at
judgment time, in code, whatever any model says. Registration *refuses* bindings the family never
allows; the `Security` family can never bind autonomous proposals.

### 2.2 The policy gate — deterministic bounds in one place

Quiet hours (midnight-crossing), a dedup ledger keyed by signal signature, a daily card cap, a
minimum gap between interruptions, a severity floor, muted kinds, and the learned per-kind
sensitivity — all checked cheapest-first in `GatePolicy::decide`. A deferral is not a loss: the
signal lands in the brief buffer. **A bound that lived in a prompt would be a suggestion; a bound
that lives in code is a bound.**

New configuration (all with serde defaults, so pre-existing configs parse unchanged):
`attention_budget`, `batching_enabled`, `digest_max_items`, `model_calls_per_tick_cap`,
`trust_ladder_enabled`, `predictor_enabled`, `anomaly_enabled`, `routine_mining_enabled`,
`insights_enabled`.

### 2.3 Judgment — the model advises, the structure decides

Three judges: **Policy** (kind + severity alone), **Heuristic** (the fixed table, the default), and
**Model** (optional, budgeted by `model_calls_per_tick_cap`). Whatever the model returns is clamped:

* a model verdict may lower a severity, never raise one;
* a verdict of `Act` for an ineligible kind becomes `Ask`;
* the trust ladder, the operator's autonomy mode, and the kill switch run *after* the model, in
  `ProactiveEngine::clamp_judgment`;
* an unparseable reply falls back to the heuristic judgment, never to silence.

Every judgment carries an **evidence trail** (`evidence.rs`): noisy-or-combined, capped at 32
items, oldest dropped first. A card without evidence is a hunch, and hunches do not become cards.

The model prompt (`build_model_prompt_with_context`) carries the signal, the learned sensitivity,
what the engine has come to believe (the insight summary), the recently declined titles, and the
rules — restated for the model and enforced in code regardless.

### 2.4 Attention & arbitration — Horvitz made arithmetic

The host reports the attention state (`engaged` / `available` / `away` / `do_not_disturb`) and the
focus depth; the engine never guesses attention. The cost model:

```
interruption_cost = attention_state_cost + 0.5 × focus_depth − urgency_discount
total_cost        = interruption_cost × ledger.budget_pressure_multiplier
```

The daily `AttentionLedger` budgets interruptions like money and rolls over at local midnight.
Arbitration scores each candidate:

```
priority = 100 × (0.30·urgency + 0.25·impact + 0.25·trust·(moment penalty) + 0.20·(1−risk))
           × (1 − 0.5·attention_cost)          [score_version = 2]
```

The weights intentionally match the storage layer's `proactive_priority` (score version 1), so
cards and candidates rank on one scale. Emission needs priority ≥ 45 and a free attention slot; the
predictor's moment score below 0.4 batches the card for later (the right card at the wrong time is
the wrong card); notes never interrupt; the rest batches into one digest card or defers to the brief.

### 2.5 Delivery — the card is the contract

`SuggestionCard` carries: priority + score version, rationale, the evidence trail, the recommended
action, the autonomy level, and an expiry (`item_ttl_hours`) after which unreviewed cards expire.
Approve / reject / ignore / snooze are first-class decisions, and every decision — through the API,
the tools, or the inbox — flows into `record_feedback`.

### 2.6 Learning — five loops, all conservative

1. **Sensitivity** (`feedback.rs`): accepts raise a kind's weight and lower its cooldown; ignores
   raise the cooldown and eventually quiet the kind. Nothing moves before `MIN_OBSERVATIONS = 5`.
2. **Trust ladder** (`trust.rs`): autonomy is earned *per kind*, never in bulk. Promotion needs ≥ 8
   decisions at ≥ 80% accepts with zero rejects and climbs one rung at a time, capped at
   L4BoundedExecute — L5 is only ever granted explicitly by an operator. One rejection steps the
   kind back down; trust falls faster than it rises. The operator mandate's ceiling always clamps.
   Every rung change is a recorded `TrustEvent`.
3. **Insights** (`insight.rs`): unlabeled observations fold into durable, decaying, evidence-backed
   beliefs (failure patterns, temporal patterns, preferences, capacity, routines). Beliefs without
   provenance are refused at creation; unrefreshed beliefs decay 10%/day and expire. The store's
   summary travels with every model judgment.
4. **Routine mining** (`routine.rs`): signatures recurring ≥ 3 times with interval regularity ≥ 0.65
   become automation *offers* — one offer per signature, ever. Detection only proposes.
5. **Anomaly detection** (`anomaly.rs`): EWMA baselines per metric with a pragmatic deviation floor
   (`stddev + 5%·|mean|`, min 1.0), z-threshold alarms on the **pre-update** rising edge, and
   re-arm hysteresis at 60% of the threshold. Flat baselines alarm on real steps; noisy ones stay
   stable.

**Sleep-time consolidation** (`BriefKind::Consolidation`): the brief machinery doubles as the
idle-time pass — insight expiry, brief-buffer accounting, watch cooldown state — so the always-on
work happens while nobody is watching, in the Letta sleep-time-compute pattern.

### 2.7 Goals — desired states, watched for divergence

`GoalTracker` holds `ProactiveGoal`s ("keep build green", "report fresh within 60 min"). A
discrepancy must outlive its grace window (hysteresis) before a `goal_discrepancy` signal fires;
recovery resets the latch. Goals only ever create *candidates*; they grant no execution authority.

### 2.8 Predictions — thin data yields no opinion

`HabitModel` keeps Laplace-smoothed hour-of-day and weekday histograms per signature and kind.
Below 5 observations it stays silent. It answers: is *now* a good moment, when will this need
attention again, and (as `PredictionReady` signals, at most two per day, only at strength ≥ 0.5)
what is about to be needed. Predictions create candidates, never actions.

## 3. Safety inventory

| Guard | Where | Semantics |
|---|---|---|
| Structural capability binding | `trigger.rs` + `engine::clamp_judgment` | Author-time declared, judgment-time enforced; unknown kinds refused at registration |
| Operator mandate | `mandate.rs` | max autonomy, allowed action kinds, USD budget, expiry |
| Autonomy mode | `policy::AutonomousMode::permits` | `Irreversible` never auto-executes in any mode |
| Trust ladder | `trust.rs` | Per-kind, evidence-earned, mandate-clamped, capped at L4 |
| Kill switch | `engine::set_kill_switch` | Halts autonomous execution within one tick; notifications continue (the AWS emergency-stop semantics) |
| Reversibility tiering | storage `ReversibilityTier` + judgment clamp | Model proposals clamped to their kind's tier ceiling |
| Attention budget + caps + gaps + quiet hours | `attention.rs`, `policy.rs` | Deterministic, in one place |
| Evaluation | `evals.rs` + `/eval/replay` | Offline replay through the real gate + judge; the four-outcome confusion matrix (CD / FA / MN / NR), precision, recall, F1, false-alarm rate |

## 4. Plugin surface

`ProactivePlugin` (`phoenix.proactive.core`):

* `validate_settings` — every value validated before anything is built;
* `activate` — builds the engine, registers the `phoenix.proactive.inbox` / `phoenix.proactive.engine`
  services, binds three agent-facing tools (`proactive_inbox_query`, `proactive_attention_set`,
  `proactive_feedback_record`), and starts the tick loop **under the host's supervision**
  (`context.spawn_task`); registration denials are logged, not fatal; a failure to supervise the
  loop is fatal;
* `health_check` — running, and the last tick is within 5× the tick interval;
* `deactivate` + host shutdown — the loop stops, the engine pauses.

HTTP API (mounted by the CLI at `/api/plugins/phoenix.proactive.core/v1`): the v1 inbox endpoints,
plus v2: `/config` (GET/PUT), `/attention` (GET/POST), `/feedback` (POST), `/insights`,
`/trust`, `/predict/{signature}`, `/brief` (POST), `/eval/replay` (POST), `/status`,
`/kill-switch` (POST), `/tick` (POST). The engine-less router still works; engine endpoints say 503.

## 5. How to operate it

```toml
# plugin settings (activation settings object)
enabled = true
tick_seconds = 20
attention_budget = 12
```

Daily rhythm: the engine learns from everything (even signals that never become cards), delivers at
most `attention_budget` interruptions a day, batches the near-misses, and renders one brief per day
at the configured slot. The operator's levers, in order of force: kill switch → mandate ceiling →
autonomy mode → attention budget → quiet hours → muted kinds → per-kind feedback.

## 6. What we verified (2026-11-02)

* `cargo build -p phoenix-proactive` — **passes** (baseline on `main` also passed).
* `cargo test -p phoenix-proactive` — **121 passed, 0 failed.** Baseline on `main`: the test target
  did not compile (20 errors: nonexistent `phoenix_config::AutonomousMode`/`JudgmentMode` paths,
  temporary-lifetime bugs in the gate tests). Those pre-existing errors are fixed in this branch.
* `cargo clippy -p phoenix-proactive --all-targets` — **0 warnings** in this crate (other crates'
  pre-existing warnings untouched).
* `cargo build -p phoenix-cli` — the downstream consumer compiles against the new API (its existing
  calls — `ProactivePlugin::new`, `SuggestionInbox::new`, `router::create_router` — are unchanged).

## 7. Research grounding

The feature set was driven by a verified survey (see
`.research/proactive-ai-agent-research.md` for full citations): ProactiveAgent/ProactiveBench
(arXiv 2410.12361 — accept/reject/ignore as the timing signal; 0.918-F1 reward model as the
"would-accept" pre-filter idea), Horvitz's mixed-initiative principles (CHI '99 — expected value
vs. cost of attention), Mark et al. (CHI 2008 — the measurable cost of interruption), the AWS
Signal-Activated Agent pattern (hot-path filtering, digests, reversibility tiering, structural
capability binding, emergency stop), LangGraph interrupts (typed, resumable approvals), Letta
sleep-time compute (background consolidation), ChatGPT Tasks / Gemini Scheduled Actions (scheduled
proactive acts), Apple Intelligence (priority notifications inside focus states), and JITAI
(decision points, tailoring variables, decision rules).

Terminology note: the "God's Eye" extractor often attributed to ProactiveAgent does not appear in
that paper — the survey verified this negatively. Phoenix's equivalent layer is the insight store,
which is named for what it is.
