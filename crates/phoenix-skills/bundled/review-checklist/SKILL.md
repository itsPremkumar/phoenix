---
name: review-checklist
version: "1.0.0"
description: The recurring pre-merge checklist distilled from the problems that keep appearing in review.
activation:
  keywords: [checklist, pre-merge, merge, review, pull request]
  exclude_keywords: [gossip]
  tags: [review]
  max_context_tokens: 1500
tools: [memory_read, memory_write, memory_search, memory_tree, fs_read, fs_find, fs_grep]
---
# Review checklist

This is the checklist of things that have actually gone wrong here before. It is not a
general style guide.

## Database operations

- Multi-step operations run in a transaction
- Every backend is updated, not just the one being tested
- Migrations are atomic, and a failing migration leaves the schema usable

## Security and data safety

- `redact_params()` is called before anything is logged or streamed over SSE
- DNS is resolved *before* the private-IP check, not after. Checking the hostname first
  and the address later is defeated by DNS rebinding.
- Destructive tools call `requires_approval()`
- Output from a worker container is untrusted
- No secrets in errors, logs or SSE frames

## String safety

- No byte-index slicing on a string that came from outside the process
- Extension and media comparisons are case-insensitive
- Path comparisons are case-insensitive where the filesystem is

## Trait wrappers and the decorator chain

- A new method on a trait is delegated in *every* implementation of that trait
- Every implementation is tested through the full chain, not in isolation
- No implementation returns a silent default for a method it does not understand

## Tests

- Files are created in a temporary directory
- No global state is mutated
- No test reaches the real network
- Network addresses in tests come from RFC 5737 (`TEST-NET`)
- The test name describes the behaviour, not the function

## Comments and documentation

- A comment explains *why*, not *what*
- A comment that contradicts the code is worse than no comment
