---
name: idea-parking
version: "1.0.0"
description: Park interesting ideas for later, resurface them periodically, and promote them into commitments when they matter.
activation:
  keywords: [park, idea, later, backburner, resurface]
  exclude_keywords: [gossip]
  tags: [office, ideas]
  max_context_tokens: 1100
tools: [memory_read, memory_write, memory_search, memory_tree]
---
# Idea parking

An idea the operator mentions once and never again is an idea that is gone. Parking is
how it survives without becoming a commitment nobody wants.

## The record

Write to `projects/commitments/parked-ideas/<slug>.md`:

- `parked_at` — when it was parked
- `source` — where the idea came from
- `relevance` — `high`, `medium` or `low`, inferred from how the operator talked about
  it. Enthusiasm is the signal. Do not inflate it.
- `tags` — the subjects it touches

The body contains an `## Activation trigger` section: the condition under which this idea
becomes worth doing again. An idea with no trigger is an idea that will never resurface,
which is the same as losing it.

## Promoting

When the trigger fires, or the operator asks, promote the idea into a commitment in
`projects/commitments/open/`. Then blank the parked file — the idea now lives as a
commitment, and two live copies will disagree.

## Dismissing

If the idea is not worth keeping, blank the parked file. Do not delete it: a dismissed
idea that comes back is usually a sign the dismissal was wrong, and the file is the
evidence.

## Rules

- Parking is not a commitment. Do not put a parked idea in the open commitments list.
- Do not park something the operator asked you to do now.
