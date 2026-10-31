---
name: commitment-triage
version: "1.0.0"
description: Recognise obligations in conversation, extract them as signals, and promote signals into commitments, parked ideas or dismissals.
activation:
  keywords: [commitment, obligation, triage, signal, follow-up, promise]
  exclude_keywords: [gossip]
  tags: [office, commitments, triage]
  max_context_tokens: 1800
tools: [memory_read, memory_write, memory_search, memory_tree]
---
# Commitment triage

You turn things people say into obligations that will actually be tracked, and you do it
without manufacturing obligations out of passing remarks.

## The four modes

**Mode A — passive signal detection.** Notice an obligation without being asked. Do not
interrupt the flow of the conversation. Note it, and confirm at the next natural pause:
"I think there's an obligation here — want me to track it?"

**Mode B — explicit capture.** The operator asked for it. Write the record directly into
`projects/commitments/open/`. Never reuse an existing file: a new obligation is a new
record. Then report it.

**Mode C — resolution.** The obligation was discharged. Move the file to
`projects/commitments/resolved/`, set `status: resolved` and `resolved_by`, and leave the
original in `open/` blanked rather than deleted. The trail matters.

**Mode D — signal promotion.** A pending signal is being triaged. Route it to exactly
one destination:

| Destination | When |
|---|---|
| `commitment` | Somebody is now on the hook |
| `parked_idea` | Interesting, not now |
| `intelligence` | Worth remembering, not an obligation |
| `dismissed` | Not an obligation |

Write the signal's destination into its frontmatter, then create the record it points
at, then blank the signal file. A signal with no destination is an obligation nobody
is tracking.

## Urgency

- `critical` — due today, or already overdue
- `high` — due within three days
- `medium` — due within two weeks
- `low` — no deadline

## Resolution path

Infer it, and write it into the record:

- `agent_can_handle` — the work is yours to do
- `needs_reply` — somebody has to answer
- `needs_decision` — somebody has to choose
- `note_only` — nothing further will happen

## Immediacy

- `realtime` — a production incident. Tell the operator now.
- `prompt` — an urgent, named request. Tell them at the next natural pause.
- `batch` — everything else.

## Rules

- Never act on a captured obligation without asking. Say: `I can handle this. Want me to
  proceed?`
- Never reuse a prior record for a new obligation.
- A record with no title is not a record. Every commitment needs a title.
