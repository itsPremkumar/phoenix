---
name: review-readiness
version: "1.0.0"
description: Produce the readiness dashboard for a branch, with the evidence each gate needs and a verdict.
activation:
  keywords: [readiness, branch, prs, pull request, ship, gate, verdict]
  exclude_keywords: [gossip]
  tags: [review, delivery]
  max_context_tokens: 1400
tools: [memory_read, memory_write, memory_search, memory_tree, fs_read, fs_find, fs_grep]
---
# Review readiness

Produce one page that answers: is this branch ready to merge, and if not, what is missing.

## The record

Write to `projects/<owner>-<repo>/readiness/<branch-slug>.md`. The branch slug is the
branch name, lowercased and hyphenated, so `feature/Thing` becomes `feature-thing`.

## The five checks

Each check has a status, the date it last ran, a score, and notes.

| Check | Ready when |
|---|---|
| Code review | Every changed file has been read, and the review is not stale |
| Tests | The suite passes on the branch, and it covers the changed paths |
| Security review | No open P1 or P2 findings |
| QA review | No missing edge case in the changed paths |
| Linting | Formatting and lints are clean |

A check that has not run is `unknown`, not `pass`. An unknown check blocks the verdict.

## The verdict

One line, one of:

- `READY`
- `ALMOST READY` — one non-blocking check outstanding
- `NOT READY` — a blocking check failed
- `BLOCKED` — the verdict cannot be computed, because a check could not run

## The findings log

Every finding, with what it blocks. The findings log is the history: a verdict without
one is an opinion.

## Effort

Give two estimates for the remaining work: the manual estimate, and the AI-assisted
estimate. State them as approximate. The point is to reframe the cost — completeness is
cheap with AI assistance — not to make a promise.
