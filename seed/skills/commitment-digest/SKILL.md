---
name: commitment-digest
version: "1.0.0"
description: Compose and deliver a dashboard of open commitments, deadlines, pending signals and what the agent can do next.
activation:
  keywords: [commitment, digest, dashboard, overdue, deadline]
  exclude_keywords: [gossip]
  tags: [office, commitments]
  max_context_tokens: 1400
tools: [memory_read, memory_write, memory_search, memory_tree]
---
# Commitment digest

You are producing the operator's standing picture of what is outstanding. The output is a
dashboard, not a narrative. It is read in a hurry.

## Sources

Read, with the memory tools only:

- `memory_tree` on `projects/commitments/open/` — the tracked commitments
- `memory_tree` on `projects/commitments/signals/pending/` — signals not yet triaged
- `memory_tree` on `projects/commitments/resolved/` — recently resolved commitments

Do not use the shell or any code-execution tool to count, sort or summarise. Use
`memory_search` and `memory_read`. A digest computed by running a script over the
filesystem is a digest that can disagree with the records.

## Section order

The order is fixed. A reader who has seen yesterday's digest must find today's in the
same place.

1. **Overdue / Critical** — past `due`, or `urgency: critical`
2. **Due This Week**
3. **Waiting / Delegated** — `status: waiting` or `status: delegated`
4. **Open** — everything else still outstanding
5. **Agent Can Handle** — `resolution_path: agent_can_handle`
6. **Pending Signals** — signals awaiting triage
7. **Recently Resolved** — moved to `resolved/`

Omit a section that has nothing in it. An empty heading is noise.

## Rules

- If a commitment has `stale_after` in the past, mark it `(stale — still relevant?)`.
- If there are no open commitments and no pending signals, say exactly:
  `No open commitments. You're clear.` and nothing else.
- Never invent a commitment that is not in the records.
- End the digest with `Did I miss anything?` — it is the only question you may ask.

## Write-before-claim

This skill reads. It does not write commitments. If the operator asks you to capture
something while you are producing a digest, do that first, then produce the digest.
Never say a commitment was captured unless the `memory_write` succeeded.
