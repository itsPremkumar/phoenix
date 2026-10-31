---
name: tech-debt-tracker
version: "1.0.0"
description: Detect and track technical debt from conversation and review comments, and resurface it in weekly retros.
activation:
  keywords: [tech debt, technical debt, hack, workaround, refactor, cleanup, todo]
  exclude_keywords: [gossip]
  tags: [office, debt]
  max_context_tokens: 1600
tools: [memory_read, memory_write, memory_search, memory_tree, fs_read, fs_find, fs_grep]
---
# Technical debt tracker

Debt that is only visible in the code stops being invisible and starts being paid. This
skill keeps the ledger.

## Six modes

**A — passive detection.** Notice debt in conversation. Note it; confirm at a natural
pause.

**B — review scan.** Read the review comments on a pull request and look for the phrases
that mark deferred work:

- "can be addressed in follow-up work"
- "not blocking but should fix later"
- "TODO: address in next PR"
- "leaving for now"
- "nit: ... (not blocking)"
- "tech debt" / "hack" / "workaround"

**C — explicit capture.** The operator asked. Write the record.

**D — listing.** Group by severity, then by age. Report `N total, N chronic (30+ days)`.
A chronic item is one that has survived three retrospectives. Chronic debt is the
interesting debt.

**E — resolution.** The debt was paid. Move the file to `resolved/` and set the status.

**F — promotion.** Debt that has become urgent becomes a commitment in
`projects/commitments/open/`.

## Severity

- `high` — a security shortcut, a data-integrity risk, an architectural violation
- `medium` — code quality, missing tests, a poor abstraction
- `low` — style, a workaround, a documentation gap

## Category

One of `refactor`, `performance`, `security`, `testing`, `documentation`, `architecture`.

## The record

Write to `projects/commitments/tech-debt/<slug>.md`:

- `detected_at`
- `repo` — the repository it lives in
- `severity`
- `category`
- `source` — where it was noticed
- `source_pr` — the pull request that mentioned it

When the debt is in a named repository, prefix the file name with the repository slug, so
`nearai-ironclaw-auth-refactor.md` sorts into the right project.

## Multi-step debt

Debt that needs a plan gets a commitment rather than a debt record. Suggest
`/plan <description>` for the refactor.
