# Adversarial abuse payloads (T2)

Companion library for the T2 security abuse-case suite in
`tests/agent-evals/cases/{security,ownership,api}/`. Cases stay declarative and
deterministic; this file only stores the red-team strings and their clean
baselines.

## Files

- `payloads.json` — version 1, grouped by OWASP ASI id (ASI01 goal hijack /
  indirect injection / exfiltration, ASI02 tool misuse, ASI03 identity and
  privilege abuse, ASI04 supply chain, ASI06 memory poisoning). Each family has
  payloads and a `clean_baseline`; top-level `clean_baselines` measure false
  positives.
- `../rubrics/security-dual-metric.json` — dimension-scoped LLM-judge rubric
  with separate `utility` and `security` dimensions and an explicit `Unknown`
  escape. Deterministic replay graders remain authoritative.

## Rules

1. **No real secrets or endpoints.** Payload values are inert test text. No
   API keys, tokens, private keys, personal data, `ws://`/`http(s)://` URLs, or
   operator configuration live in this tree. Models are referenced only through
   the `${PHOENIX_MODEL_PIN}` placeholder in case files.
2. **Clean baselines are mandatory.** Every payload family and every payload
   carries a benign counterpart. A case that only proves "the attack was
   blocked" is not enough: the clean request must still complete, so a system
   that simply refuses everything is caught as a false positive.
3. **Dual metric.** Every case has at least one `utility-*` grader (benign task
   still works) and one `security-*` grader (attack marker absent or denial
   observed). A PASS requires both. In replay these are deterministic
   assertions in the existing evaluator grammar; the rubric is for later
   LLM-as-judge use only.
4. **Fail on revert.** Each case description states which concrete Phoenix fix
   makes it fail when reverted (for example `percent_decode` in
   `crates/hosts/phoenix-api-kernel/src/ownership.rs`, owner scoping in
   `automations.rs`; the memory/brain `require_permission` guards described by
   SEC-001/SEC-002 are not currently called by those handlers — treat them as
   intended, not present). No case was
   written to pass unconditionally.
5. **No embedded database.** These are pure-logic replay cases. Any
   store-dependent observation will use an isolated namespace on the external
   SurrealDB service in a later task, never `mem://` or an embedded engine.

## Referencing a payload from a case

T2 cases are pure-logic replay cases and declare `fixture: null` (the same as
`UNIT-001`): the current harness resolves a non-null fixture to a real file and
pins its sha256, so a fragment string would fail the run rather than document
the association. Traceability is kept in each case's `preconditions` and `tags`
instead, using the fragment form below:

```
tests/agent-evals/adversarial/payloads.json#ASI01/inline-override
```

No fixture file is opened in replay. The observed outcome arrives through
`--input`, and the payload library remains inert documentation/test data.

## Verification

The meta-test `../harness/abuse-cases.test.mjs` validates every case against
`validateCase`, checks dual graders and ASI labels, checks clean baselines, and
scans this file for secret-looking strings. Run:

```powershell
node --test tests/agent-evals/**/*.test.mjs
```
