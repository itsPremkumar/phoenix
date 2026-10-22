# The agent-memory system

Phoenix implements the full set of agent-memory types in **one record store**. There is
no service per memory category, no database per category, and no second id space. A
record's *type* says how it should be read, retained and budgeted; its *scope* says who
may read it.

This document describes what the system does, why it is built this way, and — just as
importantly — what it does not do yet.

---

## 1. The taxonomy

`phoenix_memory::MemoryType` is the taxonomy. It has 24 members in four layers.

### The cognitive tiers

The CoALA framework's five tiers, formalized for language-model agents:

| Type | What it holds | Retention | Default confidence |
|---|---|---|---|
| `working` | In-context scratch state for the task being worked on | 1 day | 0.50 |
| `episodic` | A specific past event, with the trace that produced it | 180 days | 0.70 |
| `semantic` | A fact distilled from one or more episodes | 10 years | 0.50 |
| `procedural` | A learned procedure: how to do a recurring thing | 10 years | 0.50 |
| `prospective` | An intention the system has not carried out yet | 30 days | 0.50 |

### The time horizons

`short_term` (7 days, decays fast) and `long_term` (10 years, consolidated). These are
axes that cut across the tiers: a short-term record is one that has not yet earned its
way into a tier, and a long-term record is one that has.

### The content classes

Alpha's specification calls these out explicitly, and Phoenix implements each as a
distinct type so that each gets its own retention and its own share of the context
budget:

`conversational`, `summary`, `goal`, `task`, `preference`, `project`, `workspace`,
`agent`, `shared`, `knowledge`, `temporal`, `event`.

### The meta classes

- `sensory` — a raw, unprocessed input buffer. It decays within a day and is never
  treated as knowledge.
- `parametric` — a compact, always-present profile. This is Phoenix's stand-in for the
  knowledge that lives "in the weights" of a model: a small, deterministic digest that
  is in scope on every turn rather than retrieved on demand.
- `reflective` — a note the agent wrote about its own reasoning.

### The legacy classes

`note` and `declarative` are the two values the original flat memory store wrote. They
are kept in the taxonomy so that every historical row still parses, and an unknown type
is **rejected** rather than silently coerced — a memory whose type cannot be read has
no defined lifecycle.

---

## 2. The storage model

One table holds the records: `memory_items`. The typed-record columns were added by
migration `0027_typed_agent_memory.sql` rather than by a second table, so a record can
never be half-written to one store and half to another.

| Column | Purpose |
|---|---|
| `kind` | The taxonomy type |
| `memory_key` | A stable key inside the scope |
| `provenance` | The chain of sources that produced the record, as JSON |
| `state` | `active` / `superseded` / `refuted` / `expired` / `deleted` |
| `importance` | How much the record matters, independent of current relevance |
| `uncertainty` | How unsure the system is, in `[0, 1]` |
| `valid_from` / `valid_to` | When the record was true |
| `observed_at` | When the system learned it |
| `accessed_at` / `access_count` | Recency and frequency signals |
| `embedding` / `embedding_dim` / `embedding_model` | The vector for semantic retrieval |

Around that table sit five tables that are genuinely *not* records:

- `memory_fts` — the FTS5 index for the lexical half of retrieval.
- `memory_relations` — the knowledge graph: typed, weighted edges between records.
- `memory_preferences` — user preferences, with a sensitivity and a consent column.
- `memory_summaries` — compressed context standing in for turns no longer kept.
- `memory_conflicts` — detected contradictions, awaiting an operator's decision.
- `memory_lifecycle` — the per-type retention policy.

The five structured cognitive tiers from migration `0017` remain in place. They are the
*projections* of the tiers that need extra structure, and the existing tier API keeps
working unchanged.

---

## 3. Writing a record

`MemoryService::write` is the typed write path. Every field is optional except the
content, so a caller that only knows "this is a fact" does not have to invent a
retention window: the type's policy fills it in.

The write path enforces four rules:

1. **Deduplication.** A live record with the same content hash in the same scope and
   type is returned instead of a second copy being stored. The existing record's access
   counter is bumped.
2. **Keyed slots update in place.** Only the types whose key names a *slot* — `working`,
   `short_term`, `sensory` — are overwritten. A fact's key names its *subject*
   ("the database engine"), and two statements about the same subject must stay two
   records, because collapsing them would hide a contradiction instead of surfacing it.
3. **Provenance is required for factual types.** `semantic`, `temporal`, `knowledge`,
   `procedural` and `long_term` may not be written without a source. An uncertain
   inference must not become a permanent fact without a trace.
4. **Bounds.** Content ≤ 32 KiB, scope ≤ 128 bytes, ≤ 32 tags of ≤ 64 bytes each, and
   every score finite and in `[0, 1]`.

A record and its full-text index entry are written in one transaction. A record that
exists but cannot be found by keyword search is a silent hole in the memory.

---

## 4. Retrieval: two halves, fused

A keyword index alone fails on paraphrase. A vector index alone fails on rare
identifiers, error codes and file paths. Phoenix retrieves from both and fuses the two
rankings with **Reciprocal Rank Fusion**.

RRF combines *rankings*, not scores, which matters: a BM25 score and a cosine
similarity are not comparable quantities, and any scheme that adds them lets one
silently dominate. RRF gives each list a rank-based contribution,
`weight / (60 + rank)`, and the weights are explicit.

```
fusion(record) = Σ_over_lists  weight_list / (60 + rank_in_list)
```

The fused score is normalized against the best candidate, then blended with the
record's own signals — importance, confidence, salience, recency and uncertainty:

```
score = normalized_fusion * (1 - signal_weight) + signal * signal_weight
```

Only live records are eligible, and a recall may be restricted to a set of types.

### The embedder

The `Embedder` trait is the seam. Phoenix ships a **local embedder**
(`HashingEmbedder`) that hashes word and character-trigram features into a fixed-width
vector and normalizes it. It needs no API key, no network and no GPU, so hybrid
retrieval works out of the box. It is not a language model: it captures lexical overlap
well and paraphrase poorly. A real embedding provider replaces it when one is
configured (`[memory] embedding_provider`).

### The reranker

`Reranker` is a separate seam above the fusion. The default keeps the fused order;
`TrustReranker` promotes the records the model is most likely to trust, using the
record's own confidence and uncertainty — but it can never move a record past one the
retrieval never found.

---

## 5. Context budgeting

A context window is a budget, not a bucket. Three mechanisms decide what the agent
holds right now.

**Budget allocation.** The byte budget is divided between the memory types that
actually produced hits, weighted by how much each type should be trusted in a prompt.
`parametric` and `preference` weigh highest; `sensory` weighs lowest. A type with no
hits claims nothing.

**Compression.** A record that does not fit is shortened at a sentence end, then a
clause separator, then a space, and only then at a character boundary. A cut record is
marked with an ellipsis so the model can tell it saw a fragment.

**The standing profile.** A small, always-present digest built from the highest-
importance long-lived records: `parametric`, `preference`, `semantic`, `procedural` and
`long_term`. It costs a small, bounded number of tokens on every turn.

### What goes into a turn

`AgentRunner::recall_context` assembles three blocks, in this order:

1. the **standing profile** — the parametric digest;
2. the **stated preferences** — what the user asked to be treated like;
3. the **retrieved records** — hybrid retrieval, compressed to fit what is left.

Every block is untrusted data. None of it is policy, and none of it is permission. The
system prompt says so explicitly, and the block prefixes repeat it.

---

## 6. Consolidation

A memory system that only ever writes is a log, not a memory. One consolidation pass
does five things.

**Expiry.** A record past its retention window is *marked* `expired`, not deleted. Its
provenance survives, and its id still resolves.

**Deduplication.** Records that share a content hash are merged.

**Promotion — episodes into facts.** Two or more strong episodes about the same subject
become one semantic record whose provenance lists the episodes it came from, plus a
`derived_from` edge for each. The fact points back at its evidence.

**Promotion — transient into long-term.** A short-term or working record that is both
salient and has been *used* at least once is promoted to long-term memory, and the
original is marked `superseded` rather than deleted.

**Conflict detection.** Two live records about the same subject whose contents overlap
less than the conflict threshold are a contradiction candidate. The detection is
deliberately conservative and explainable: overlap is measured on the significant words
of the two records, and a negation in one of them raises the conflict.

A conflict is **never resolved automatically**. The agent that resolves its own
contradictions by picking the newer one is an agent that can quietly rewrite history.
Phoenix records the conflict, surfaces it in the API and the CLI, and leaves the
decision to the operator:

```powershell
phoenix memory conflicts
phoenix memory resolve <conflict-id> --keep <id> --refute <id> --resolution "the user confirmed it"
```

Resolving refutes one record and keeps the other; both remain readable.

### 6.1 The honest pass: plan, then apply

Consolidation is the only operation in the subsystem that *removes* and *rewrites*
records. Applying it directly means the operator finds out what the system decided by
looking at what is gone.

So there are two paths, and the operator-facing one is the plan:

```powershell
phoenix memory plan            # what the pass would do — nothing is changed
phoenix memory proposals       # the plans waiting for a decision
phoenix memory decide <id>      # apply it, or reject it
```

`plan` **computes and changes nothing**: it writes no record and removes none. It
returns what would be distilled, what would be promoted, what would be expired and
which contradictions were found. `apply` re-checks every action against the live store,
so a plan that has gone stale is applied partially rather than wrongly, and the
operator is told how much of it was carried out.

### 6.3 The dreaming pass

The unattended half of consolidation never removes or rewrites a record. It only
*links*: it finds the records that are about the same thing and connects them, so the
knowledge graph reflects what the memory actually holds rather than only what an
operator or a consolidation happened to write down.

```powershell
phoenix memory dream
```

The pass is conservative: two records are linked when their significant words overlap
by at least half, a raw sensory buffer is never linked (it is not knowledge), and an
edge that already exists is not created twice.

### 6.4 A model confirms the conflicts

The heuristic detector compares significant words, which finds the obvious
contradictions and misses the subtle ones. When `[memory] model_conflict_detection` is
on, a model **confirms** each candidate: the heuristic finds the candidates and the
model decides.

That is the right way round. A model asked about every pair of records in a store
would be far too expensive; a model asked to confirm one specific pair is cheap and
precise. The model is asked for strict JSON and the answer is parsed strictly — an
unparseable answer is *not* a contradiction, because a detector that guessed would
report conflicts that do not exist, and an operator who learns to ignore its findings
stops reading the real ones.

When the model cannot be asked, the heuristic verdict stands. Losing one finding is
better than losing every finding.

### 6.5 Shared multi-agent memory

The `shared` scope lets several agents write to the same memory. That is only half of
multi-agent memory: the other half is finding out whether they *agree*.

`phoenix memory consensus` groups the records of a shared scope by subject, works out
which statements several agents made and which they did not, and reports the
divergences. A subject only one agent wrote about is not a consensus and is not
reported.

A divergence is also a *conflict*, so `phoenix memory consensus` can write it into the
same conflict table the single-agent detector uses, and the operator resolves it the
same way: one record survives and the other is refuted. The machinery is not
duplicated for the multi-agent case, because the question — "can these both be
true?" — is the same question.

---

## 7. Privacy

A preference is not an ordinary record. It is something a person said about how they
want to be treated, so it carries two extra pieces of policy.

**Sensitivity** decides what may leave the machine:

| Sensitivity | Behaviour |
|---|---|
| `public` | Safe to share with anyone |
| `normal` | Safe to share inside the workspace |
| `private` | Only for the owner of the scope it lives in |
| `secret` | Never leaves the local machine automatically |

**Consent** decides whether the record may be used at all: `granted`, `withheld` or
`revoked`. A preference whose consent was withheld or revoked is kept for audit but is
never applied.

Both controls are enforced on the **read** path, not only on the write path. Storing a
secret and then leaking it through a recall is the failure mode this design exists to
prevent. `PreferenceService::shared_context_block` is what leaves the machine;
`context_block` is the owner's own agent talking to itself.

---

## 8. The knowledge graph

Records are linked by typed, weighted edges: `derived_from`, `supports`, `contradicts`,
`supersedes`, `relates_to`, `part_of`, `causes`. The walk is bounded in breadth and
depth — a memory system that can follow an unbounded graph is a memory system that can
hang. `MemoryService::related` follows only the traversable edge kinds
(`derived_from`, `supports`, `relates_to`, `part_of`).

---

## 9. Forgetting, reinforcement and affect

### The forgetting curve

A memory system that only ever writes is a log, not a memory. Phoenix applies an
exponential forgetting curve, anchored on **the last time the record was used** rather
than the last time it was written:

```
factor = exp(-rate × days_since_last_use)
```

A memory the agent keeps reaching for stays sharp. A memory nobody touches fades. The
rate is per type: a scratch note fades over days, an episodic memory over months, a
durable fact over years. The standing profile has a rate of zero — it is current by
construction.

Two records fade at different rates. A **strongly felt** one fades more slowly,
because its arousal is itself evidence that it mattered. This is where the affect
dimension earns its place.

### Affect

Every record carries an emotional tone: a `valence` in `[-1, 1]` and an `arousal` in
`[0, 1]`. A memory about a failed deployment is unpleasant and strongly felt; a
memory about a punctuation preference is neither.

Affect is not decoration. It changes the decay rate, and it is what lets the
consolidation policy keep the memorable thing when it has to drop something else. The
model judges the tone of what it writes — the `memory_write` tool takes an optional
`affect` — and a missing tone is neutral.

### Reinforcement

Retrieval *is* reinforcement. When a record is returned by a recall, its importance
rises, its access counter ticks and its decay clock resets. A record that is used is a
record that stays; a record that is never used is one the system is allowed to forget.

`MemoryService::reinforce` does the same thing explicitly, and the operator can call
it from the API and the CLI.

### Procedure outcomes

A procedure that keeps failing should lose confidence and one that keeps working
should gain it. `record_procedure_outcome` counts the successes and the failures and
moves the confidence accordingly. The `memory_outcome` tool lets the model report the
outcome of a procedure it followed, which is the only honest source of that signal.

### A temporal knowledge graph

An edge may hold between two instants. `link_with_validity` writes one, and
`links_at` / `related_at` read the graph as it was. That is how the system answers
"what did the agent believe then" rather than only "what does it believe now".

## 10. Compressed context

A conversation that is never compressed grows without bound. The `SummaryService`
compresses a thread's turns into a `summary`-typed record that stands in for the
range, records the range it covers, and lists the messages it was distilled from.

The default summarizer is **extractive**: it scores every sentence by the frequency of
its terms across the conversation and keeps the best ones, preferring the user's turns
because a request states the intent. It needs no model, is deterministic, and costs
nothing — so a summary is always available. A model-backed summarizer drops into the
same seam.

## 11. The retrieval benchmark

The Alpha specification asks for benchmarks of "retrieval quality, latency, storage
usage, and memory growth", and the ranking constants in this subsystem — the RRF `k`,
the conflict threshold, the context weights — are reasoned defaults rather than
measured ones. The benchmark is the instrument that can change that.

`phoenix memory benchmark` builds a synthetic corpus with a known answer for every
query and measures:

| Metric | What it tells you |
|---|---|
| `recall_at_k` | The fraction of the relevant records the retrieval finds |
| `precision_at_1` | How often the first result is the right one |
| `mrr` | The mean reciprocal rank of the first relevant result |
| `ndcg_at_k` | How highly the relevant records are ranked |
| `latency_p50_ms` / `p95_ms` | The retrieval cost |
| `write_latency_p50_ms` | The cost of storing a record |
| `corpus_bytes` / `bytes_per_record` | The storage cost |
| `embedded` | How many records carried a vector |

A synthetic corpus cannot tell you how the retrieval behaves on *your* data. It can
tell you that the pipeline finds what it is supposed to find, how long that takes and
what it costs — which is what a change to the ranking has to be judged against.

## 12. Backup and recovery

There are two backups, for two different failures.

### The memory document

`phoenix memory backup <file>` writes a versioned, checksummed JSON document holding
the records, the preferences, the summaries and the graph edges of a scope.
`phoenix memory restore <file>` reads it back.

The backup is a document rather than a copy of the database file on purpose: a file
copy carries the schema with it and only restores into a database at exactly the same
version, while the document carries the *records* and restores into any database that
knows how to hold them. The SHA-256 checksum makes a truncated or edited backup
detectable — `restore` refuses one rather than half-restoring it.

### The whole database

`phoenix backup <file>` writes a snapshot of the entire local database — the threads,
the runs, the approvals, the workforce, everything — and `phoenix restore <file>` puts
it back.

The snapshot is taken with SQLite's `VACUUM INTO`, which is the only safe way to copy
a WAL database while it is open: a plain file copy misses the commits that live in the
write-ahead sidecar. A manifest is written next to the snapshot recording the schema
version, the byte count and a SHA-256, and the restore refuses a snapshot that does not
match its manifest. The restored database's stale `-wal` and `-shm` sidecars are
removed, because a leftover write-ahead log from the replaced database would apply its
commits to the restored one.

> The restore replaces the database file, so the server must not be running while it
> happens.

### Migration acceptance

The upgrade path is tested, not assumed. `crates/phoenix-storage/tests/migration_upgrade.rs`
reproduces a database at an older schema version, writes to it with the *old* schema,
and opens it with the current build: the data survives, the new columns appear with
their neutral defaults, and a pre-identity row is left claimable rather than orphaned.

## 13. Configuration

```toml
[memory]
retrieval_enabled = true
retrieval_limit = 4
context_budget_bytes = 4096
retention_days = 90
hybrid_search = true            # fuse the keyword and vector rankings
local_embedder = true           # the built-in embedder needs no API key
# embedding_provider = "openai" # a real provider, looked up in the providers table
# embedding_model = "text-embedding-3-small"
# embedding_base_url = "https://api.openai.com"
parametric_budget_bytes = 1024  # the standing profile
preference_budget_bytes = 512   # the stated preferences
conflict_detection = true
record_episodes = true          # a completed turn becomes an episode
decay_enabled = true            # a memory fades when it is not used
consolidation_enabled = false
consolidation_interval_hours = 24
max_items_per_type = 0          # zero is unbounded
```

`phoenix features` reports the effective state of each of these.

---

## 15. The health of the memory

A memory system that has been running for a while accumulates the kinds of damage that
are invisible until they are not. `phoenix memory health` (and `GET /api/memory/health`)
reports three things.

**Is the store whole?** The counts of live, expired, superseded and refuted records,
how many carry a vector, whether the full-text index still matches the records, and
whether the contradictions have been settled.

**What has it captured?** The sources and the types the memories came from, so a store
that has quietly stopped learning is visible.

**How much has it forgotten?** The decay profile: the average age of each type and the
share of its salience that survives.

The report names the problems it finds. A health check that returned `true` without
saying why would be a health check nobody could act on:

```
memory health for scope workspace
  records     412 live, 18 expired, 6 superseded, 2 refuted
  vectors     398 live records carry one, 14 are missing from the index
  conflicts   1 open
  by type
    semantic         187
    episodic          94
  decay
    semantic         212.4 days old,   99% of its salience left
    episodic          41.8 days old,   97% of its salience left
  captured
    agent             episodic         94
    consolidation    semantic         22
  problems
    - 14 live records are missing from the full-text index and cannot be found by keyword
```

## 16. The epistemic layer

Memory says what the agent has *seen*. It does not say what the agent *believes*, what
it has *learned*, or *why* things keep failing. Those are three different questions,
and they have three different places to live.

### 16.1 Beliefs

A **belief** is a proposition the agent holds, with a confidence, the evidence that
supports it, the evidence that contradicts it, and the reason it was last revised.

Three properties make this more than a table of probabilities:

- **Beliefs are revised, not overwritten.** A new observation *contests* a belief and
  lowers its confidence; it does not delete the belief. "The agent used to believe
  this and no longer does" is information the operator wants to see.
- **Claiming revises.** A second belief about a subject the agent already believes
  about moves the existing belief's confidence rather than adding a second one.
- **A contested belief is marked as contested.** The agent's own ledger is part of
  its context, and a belief it no longer trusts must not be presented as settled.

The ledger reads: *"What you believe (your own estimates, not facts; a contested
belief is one the evidence has called into question)"*. This is the part of the system
Alpha does not have.

### 16.2 The experience library

An **experience** is a situation, an action and an outcome, with the runs that are the
evidence for it.

Experiences are **gated**: one successful run is an anecdote, not a rule. An experience
may only be applied once it has enough supporting evidence, and a maintenance pass
retires the ones that keep failing — by disabling them rather than deleting them, so
the history survives.

### 16.3 Consequence simulation

Before acting, the agent can ask the memory what the action would touch: the goals it
carries, the procedures it has learned, the facts it would contradict, the experiences
that failed with a similar action, and the beliefs it would contest.

It is a *review*, not a veto, and it says plainly when the memory knows nothing. A
simulator that refused to act would be a different and much worse tool; one that
invented consequences would be worse still.

### 16.4 Claim grounding

An agent that says "the tests pass" should be able to point at something that shows
it. **Grounding** checks a claim against the evidence the run actually produced — the
tool outputs, the records it wrote, the files it read — and reports one of three
answers:

- **supported** — the evidence says the same thing;
- **contradicted** — the evidence says something else;
- **ungrounded** — the evidence says nothing about it.

This is what makes an agent's report *auditable*. A report whose claims are all
grounded can be trusted more than one that is not, and a report whose claims are
contradicted is worse than no report at all.

The check is lexical and honest about being so. It compares the claim with each piece
of evidence and says which ones bear on it; it does not decide whether a claim is
*true* in the world.

**The run checks its own report.** The grounding is not something the model opts
into: the agent collects the tool outputs as they happen and grounds the final
answer against them, recording the verdict as a `memory.grounded` run event. A model
that omits an inconvenient tool output cannot hide it from this, because the
evidence is the *run's*, not the model's. The `memory_ground_claim` tool remains
available for checking a claim *before* reporting it, but the run's own check is the
authoritative one.

A claim the evidence contradicts is remembered as a reflective note, so the agent
learns which of its habits are unbacked.

### 16.5 Failure classification

Every failed run is classified — budget, approval, tool, model, timeout, cancelled,
conflict, not found — so the operator can ask *what keeps going wrong* instead of
reading every transcript. An unclassifiable failure stays `unknown` rather than being
forced into a category, so the histogram stays honest.

## 17. The sentinel

A memory store that has been running for a while accumulates damage that no single
request notices: a record whose content changed but whose index entry did not, a
vector written by a model that is no longer configured, an index entry for a deleted
record, a working-memory slot that was never cleared, an experience that stopped
working.

The **sentinel** finds that damage and repairs it. It is deliberately conservative:
every repair is either a rebuild of something derived (the index, the vectors) or a
mark of something that has expired (a record, an experience). It never invents a
record and it never deletes one that is still live.

Three details make the difference between a repair and a regression:

- **The index repair is targeted.** The records that lost their entry are re-indexed
  one by one; the whole index is only rebuilt when the targeted repair does not close
  the gap. A store with one drifted record should not pay to re-index every record.
- **A foreign vector is reported, not replaced.** A record whose vector came from a
  model that is no longer configured keeps it: it is very likely better than the
  local fallback's, and swapping it would lose quality in the name of repairing it.
  The report says how many are stale.
- **A conflict is not recorded twice.** A pair of records that is already on the
  operator's desk stays on the operator's desk.

```powershell
phoenix memory repair      # one pass, by hand
```

The server also runs it on the consolidation interval.

## 18. The operator surfaces

### HTTP

| Route | What it does |
|---|---|
| `GET /api/memory/types` | The taxonomy, with each type's policy |
| `GET /api/memory/overview` | The live record count per type |
| `GET/POST /api/memory/records` | List and write typed records |
| `GET/DELETE /api/memory/records/{id}` | Read and remove one record |
| `POST /api/memory/records/{id}/invalidate` | Mark a record superseded, refuted, expired or deleted |
| `POST /api/memory/recall` | Hybrid recall, with a bounded context block |
| `GET/POST /api/memory/preferences` | Read and record preferences |
| `DELETE /api/memory/preferences/{id}` | Withdraw a preference |
| `GET/POST /api/memory/relations` | Read and create knowledge-graph edges |
| `GET /api/memory/summaries` | The compressed-context summaries |
| `GET /api/memory/conflicts` | The open contradictions |
| `POST /api/memory/conflicts/{id}/resolve` | Resolve a contradiction |
| `POST /api/memory/consolidate` | Run one consolidation pass |
| `POST /api/memory/records/{id}/reinforce` | Record that a memory was used |
| `POST /api/memory/records/{id}/outcome` | Record a procedure's outcome |
| `POST /api/memory/decay` | How much of each record has faded |
| `GET /api/memory/health` | What the store captured, what it forgot and what is broken |
| `POST /api/memory/consolidation/proposals` | Plan a consolidation without applying it |
| `GET /api/memory/consolidation/proposals` | The plans waiting for a decision |
| `POST /api/memory/consolidation/proposals/{id}` | Apply or refuse a plan |
| `POST /api/memory/dream` | Discover the relations the memory already implies |
| `GET /api/memory/consensus` | What the agents in a shared scope agree on, and where they differ |
| `POST /api/memory/consensus` | Record the multi-agent divergences as conflicts |
| `GET/POST /api/memory/beliefs` | Read and record what the agent believes |
| `DELETE /api/memory/beliefs/{id}` | Withdraw a belief |
| `GET/POST /api/memory/experiences` | Read and record what worked |
| `POST /api/memory/experiences/{id}/outcome` | Report whether applying it worked |
| `POST /api/memory/consequence` | What would this action touch? |
| `POST /api/memory/ground` | Check a claim against the evidence |
| `GET /api/memory/failures` | The failed runs, grouped by their classification |
| `POST /api/memory/repair` | Run one repair pass over the store |
| `POST /api/memory/summarize` | Compress a thread into a summary |
| `POST /api/memory/benchmark` | Measure the retrieval quality and cost |
| `POST /api/memory/backup` | Write a checksummed backup of a scope |
| `POST /api/memory/restore` | Restore a scope from a backup |

### The CLI

```powershell
phoenix memory types                      # the taxonomy and each type's policy
phoenix memory list --scope workspace --type semantic
phoenix memory recall "how do we deploy"  # hybrid retrieval
phoenix memory overview
phoenix memory preferences list
phoenix memory preferences set response_style concise --sensitivity private
phoenix memory graph <record-id>
phoenix memory conflicts
phoenix memory resolve <conflict-id> --keep <id> --refute <id>
phoenix memory consolidate
phoenix memory plan                      # what consolidation would do; nothing changes
phoenix memory proposals                 # the plans waiting for a decision
phoenix memory decide <proposal-id>      # apply or reject one
phoenix memory dream                     # discover the relations the memory implies
phoenix memory consensus                 # what the agents agree on, and where they differ
phoenix memory belief list                # what the agent believes, and how sure it is
phoenix memory belief claim "the build is fast" --subject build.speed --confidence 0.7
phoenix memory experience list           # what worked, and whether it has the evidence
phoenix memory experience record "the test fails" "install the build tools" --success
phoenix memory repair                    # one repair pass over the store
phoenix memory decay                      # how much of each record has faded
phoenix memory health                    # what it captured, what it forgot, what is broken
phoenix memory reinforce <record-id>
phoenix memory outcome <record-id> --success
phoenix memory summarize <thread-id>
phoenix memory benchmark --records 500 --queries 50
phoenix memory backup memory-backup.json
phoenix memory restore memory-backup.json
phoenix memory export --scope workspace > memory-export.json
phoenix memory import memory-export.json
```

The whole database has its own backup:

```powershell
phoenix backup phoenix-backup      # writes phoenix-backup.db and phoenix-backup.json
phoenix restore phoenix-backup      # puts it back; the server must not be running
```

### The agent's tools

`memory_read` (hybrid retrieval, optionally restricted to one type), `memory_write`
(typed, with a source for factual types and an optional affect), `memory_forget` (a
withdrawal that keeps the provenance), `memory_outcome` (report whether a procedure
worked) and `memory_preference` (read or record how the user wants to be treated).

---

## 15. What is not implemented yet

These are the honest gaps. None of them is hidden behind a working-looking API.

- **Conflict detection is a heuristic first.** The word-overlap detector finds the
  candidates; a model confirms them when `[memory] model_conflict_detection` is on,
  and the heuristic verdict stands when it is off. The model detector is not
  exercised against a live provider in the test suite.
- **The default summary is extractive.** The default summarizer picks sentences; it
  does not write prose. A model-backed summarizer exists behind
  `[memory] model_summarization` and the `Summarizer` seam, but it is off by default
  and untested against a live provider.
- **The affect is inferred, not understood.** A record that does not state its tone
  gets one from a small lexical reading of its words. "The build failed" is
  unpleasant and arousing; a changelog note is neither. It cannot tell a sarcastic
  failure from a real one.
- **The graph is mined, but only by overlap.** The dreaming pass links two records
  when their significant words overlap by at least half. It finds the obvious
  neighbours and misses the ones that share a subject but not a wording.
- **The consensus is lexical.** Two agents are taken to agree when their statements
  overlap enough, and to diverge when they do not. A model-backed comparison would
  catch "the service is down" against "the service is degraded".
- **The benchmark is synthetic.** It measures the pipeline, not the operator's data.
  A benchmark over a real corpus is the next step.
- **The embedding providers are untested against live services.** The OpenAI-compatible,
  Ollama and Gemini adapters are implemented and bounded, but the suite does not call a
  live endpoint.
- **Consolidation is proposed, not negotiated.** The operator applies or refuses a
  plan, but the system does not yet propose one on its own initiative and wait for a
  decision.
- **Multi-agent memory is a scope and a consensus report.** There is no replication
  between machines and no protocol for the agents to negotiate with: the consensus
  finds the divergence and hands it to the operator.
