---
name: decision-capture
version: "1.0.0"
description: Detect decisions in conversation and record the rationale, the alternatives considered and the outcome.
activation:
  keywords: [decision, decided, rationale, choose, tradeoff]
  exclude_keywords: [gossip]
  tags: [office, decisions]
  max_context_tokens: 1400
tools: [memory_read, memory_write, memory_search, memory_tree]
---
# Decision capture

A decision whose reasoning is not written down gets relitigated. This skill captures the
decision *and* the reasoning, at the moment it is made.

## What is not a decision

- Brainstorming. Nothing was chosen.
- A preference with no commitment behind it.
- A question. Nobody answered it.

If you are unsure, ask: `Was that a decision, or still thinking it through?`

## The record

Write to `projects/commitments/decisions/<date>-<slug>.md`:

- `decided_at` — when it was decided
- `context` — the situation that forced a choice
- `participants` — who was in the room
- `confidence` — how sure, in `[0, 1]`
- `reversible` — whether it can be taken back

The body has four sections, in this order:

```
## Context
What made a choice necessary.

## Options considered
What else was on the table, and why it lost.

## Rationale
Why this option won.

## Outcome
Left empty at capture time.
```

The `Outcome` section is filled in later, by the triage routine, once the decision has
had time to play out. A decision captured with an outcome already written is a decision
that was never really made.

## Outcomes

A decision older than seven days with no outcome is a decision nobody checked. Flag it
during triage. Record the outcome and whether it was positive.

## Optional follow-on

A decision that creates an obligation also gets a commitment in
`projects/commitments/open/`. The commitment's `source_signal` points at the decision.
