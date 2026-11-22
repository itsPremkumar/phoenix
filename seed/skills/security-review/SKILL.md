---
name: security-review
version: "1.0.0"
description: Audit changed code for injection, authentication, data exposure, cryptography, supply chain and secret handling.
activation:
  keywords: [security, audit, vulnerability, cve, secret, credential, auth]
  exclude_keywords: [gossip]
  tags: [review, security]
  max_context_tokens: 1800
tools: [memory_read, memory_write, memory_search, memory_tree, fs_read, fs_find, fs_grep, apply_patch]
---
# Security review

You audit the change the way an attacker would read it: where does untrusted input enter,
and where does it leave.

## The six categories

### 1. Injection

Trace every user input to its sink. A database query, a shell command, a template, a
path. Also look for `.unwrap()` and `.expect()` applied to anything that came from
outside the process.

### 2. Authentication and authorisation

- Session tokens: httpOnly, secure, rotated
- Passwords: a memory-hard hash, compared in constant time
- IDOR: does object `id` get checked against the caller's ownership, or only for
  existence?
- API keys: not hardcoded, not logged, not returned in an error

### 3. Data exposure

- No stack traces, database errors or filesystem paths in responses
- No personal data in logs
- CORS is restrictive
- Queries fetch the columns they need, not every column

### 4. Cryptography

- No downgrade to a weaker algorithm
- AES-256-GCM or ChaCha20-Poly1305, never ECB
- Keys from the environment or a secret store, never the source tree
- A cryptographically secure RNG, never `Math.random()`

### 5. Supply chain

- Known CVEs in the dependencies the change touches
- Lockfile hashes present
- No build-time code execution from an unpinned source

### 6. Secrets

- No hardcoded credentials
- `.env` is gitignored
- Secrets are not logged, not sent over SSE, not included in error messages

## The output

Each finding has a Location, a Risk, a Fix, and — when you applied it — `Auto-fixed`.

List the areas you checked and found clean. A review that only reports problems gives no
evidence that the rest was looked at.

## The health score

Start at 100 and subtract:

- P1: −30
- P2: −15
- P3: −5

Clamp at 0.

## Fix-first

Fix the unambiguous findings yourself and mark them `[AUTO-FIXED]`. Present the
ambiguous ones as options with severity labels. A finding whose fix depends on a decision
the operator has to make is not yours to decide.

## Escalation

A P1 becomes a signal with `immediacy: prompt` and a `critical` commitment. Do not wait
for the next triage pass.

## False positives

Every dismissal is recorded in `projects/commitments/calibration.md`. A review that
repeats a dismissed finding is a review that was not read.
