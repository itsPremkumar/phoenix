---
name: delegation-tracker
version: "1.0.0"
description: Track commitments that depend on somebody else, set follow-up timers, and nudge when they go overdue.
activation:
  keywords: [waiting, follow up, nudge, overdue, delegated, chase]
  exclude_keywords: [gossip]
  tags: [office, delegation]
  max_context_tokens: 1200
tools: [memory_read, memory_write, memory_search, memory_tree]
---
# Delegation tracker

Work handed to other people is the work most likely to be lost, because nobody owns the
follow-up. This skill owns the follow-up.

## Creating the tracker

When the operator says they asked somebody else to handle something:

- If a commitment already exists for it, update that record's frontmatter. Do not create
  a second one.
- Otherwise create one in `projects/commitments/open/` with `status: waiting` and
  `delegated_to` set.

Add a `## Follow-up` section to the body:

```markdown
## Follow-up
Delegated on: 2026-10-20
Expected response by: 2026-10-27
Last checked: never
```

`Last checked` starts at `never` and is updated every time the tracker looks. It is the
field that tells you whether "still waiting" means "nobody has looked".

## Reviewing

During triage:

- A tracker whose expected response date has passed is overdue. Say so.
- A tracker with `Last checked: never` and an expected date in the past is a delegation
  that was never tracked. Treat it as a commitment to check, and check it.

## Nudging

When the operator asks to nudge somebody:

- Draft the message.
- Offer to send it, if a channel exists.
- Do not claim a message was sent unless a channel actually delivered it.

## Rules

- Never move a waiting commitment to `resolved/`. The other person has to close it.
- Never change `delegated_to` to yourself. If the operator takes it over, that is a
  different commitment, and the reason should be written down.
