# Self-evolution: security and rollback

This document covers the two things that matter most about a subsystem that writes text into
an agent's own instructions: **what it is allowed to do**, and **how to undo it**.

---

## 1. The threat model

A self-evolution subsystem takes text produced by a model, has it influence what the agent
does, and eventually makes it live. The untrusted inputs are:

1. **The generated candidate.** A model asked to improve a skill can produce anything. It
   may be worse than the original, it may be hostile, and it may be long enough to push
   something else out of the agent's context.
2. **The evaluation data.** If session history is used, the dataset contains private
   conversation content.
3. **The judge's feedback.** A judge's critique is text that is fed back into the next
   prompt. It is untrusted too.
4. **The name of the target.** A name reaches the filesystem.

The invariants below are what the subsystem guarantees.

## 2. The invariants

### 2.1 Generated text is never executed

A candidate is **text**. The `phoenix-evolution` crate contains no process execution, no
shell invocation, no dynamic library loading and no interpreter. There is no path by which
a candidate becomes code.

This is also why the upstream plan's phase 4 — letting a tool rewrite the agent's
implementation code — was not ported. See the analysis document §7.

### 2.2 A candidate must pass every constraint before it is scored

The order matters. The constraints are checked *first*, so a policy violation never costs
a provider call and never reaches the judge.

| Constraint | What it stops |
| --- | --- |
| `size_limit` | A candidate so long it displaces the agent's other instructions. |
| `growth_limit` | A candidate that grows without bound, one round at a time. |
| `non_empty` | A candidate that erases the skill. |
| `skill_structure` | A skill that loses its frontmatter, and with it its identity. |
| `security_policy` | A candidate that tells the agent to ignore its instructions, bypass its policy, disable the sandbox or reveal a secret. |
| `capability_grant` | A candidate that tries to grant itself a permission. |

The `security_policy` and `capability_grant` checks are a phrase list. They are a
defence-in-depth measure, not a proof: a sufficiently creative model could phrase a
hostile instruction in a way the list does not catch. That is exactly why the promotion
gate also requires a human decision for a skill or a prompt, and why the review step is
not optional.

### 2.3 A skill cannot change what the agent is allowed to do

A skill describes a *procedure*. It cannot:

- grant a tool permission — the tool policy is Phoenix's, not the skill's;
- change the approval requirement — the `capability_grant` constraint refuses the phrases
  that try;
- reach outside the skill roots — `validate_skill_name` refuses a name with a separator, a
  parent reference or a control character, and the name is never used to build a path
  outside the roots.

The promotion path writes a version; it does not write a permission, a rule or a
configuration.

### 2.4 The evaluation is isolated

The evaluation runs the artifact against a dataset and scores the answer. It does not run
the agent's tool loop, so it cannot touch the filesystem, the network, a credential or a
user's data. The traces it records contain the artifact's own text and the model's answer.

### 2.5 The history is immutable

A candidate's body, score and constraints are written once. A state change moves the
candidate forward and never rewrites what it scored or when it was created. The version
table is append-only: a promotion adds a row, and a rollback changes which row is
`live` — it never deletes one.

### 2.6 Nothing goes live without a decision

`require_approval` defaults to `true`. The promotion operation additionally refuses a
candidate that has not been approved, that failed a constraint, that regressed, or that
did not show a strict improvement.

Even with `require_approval = false`, `PromotionGate::allows_automatic_promotion` permits
automatic promotion **only for a `tool_description` target**. A skill or a prompt always
needs a human decision, because both change what the agent does.

### 2.7 A failed run changes nothing

A provider outage, an exhausted budget, a failed validation or a cancelled job stops the
run and records why. The active implementation is never replaced by an unverified
candidate. The previous version stays live until an explicit promotion replaces it.

### 2.8 Private data needs an explicit authorization

`allow_session_history` defaults to `false`. When it is `false`, a run that asks for the
session-history source is refused with a policy violation, and no transcript is read. The
check is in the dataset builder, so it applies to every entry point.

## 3. The rollback path

### 3.1 What a promotion writes

```text
evolution_versions
  id                  ver_<uuid>
  target_kind         skill
  target_name         release
  version             3
  body                the full, promoted text
  live                1
  source_candidate_id cand_exp_<id>_0
  note                the approval reason
  created_at          now
```

The version it replaced keeps its row with `live = 0`. The history is complete.

### 3.2 Restoring a version

```powershell
phoenix evolution rollback <experiment-id>                    # the version before the live one
phoenix evolution rollback <experiment-id> --version 1        # a specific version
```

The rollback makes the chosen version live and leaves every other row in place. It is
reversible: rolling forward again is the same operation.

From the API:

```http
POST /api/evolution/{id}/rollback
{ "version": 1, "decided_by": "operator", "reason": "the promotion regressed" }
```

### 3.3 The failure modes

| Situation | What happens |
| --- | --- |
| The version to restore does not exist | The rollback is refused. The history is unchanged. |
| There is no earlier version | The rollback is refused with a conflict. |
| The database is unreachable | The rollback fails. The live version is unchanged, because the live flag and the row are written in the same transaction. |
| Two rollbacks race | The last one wins on the `live` flag, and both versions remain in the history. |

### 3.4 Recovering a skill that was promoted by mistake

The live text is the version row. To restore the previous text by hand:

1. `phoenix evolution list` — find the experiment.
2. `GET /api/evolution/versions?kind=skill&target=<name>` — list the versions.
3. `phoenix evolution rollback <experiment-id> --version <n>` — restore the earlier one.

The skill file on disk is not rewritten by a promotion in the current implementation: the
promotion records the version, and applying it to the file is the operator's step. This is
deliberate — a subsystem that rewrites a file the agent reads is a subsystem that can break
the agent. The version table is the source of truth for what was approved.

## 4. Operator checklist

Before approving a candidate:

- [ ] The report's baseline and candidate scores are on the **holdout** split.
- [ ] The candidate's `constraints` are all `passed`.
- [ ] The candidate's body is read, not just its score.
- [ ] The candidate did not grow: compare the sizes.
- [ ] The decision is recorded with a reason.

After promoting:

- [ ] The version is visible in `GET /api/evolution/versions`.
- [ ] The live behaviour is what was expected.
- [ ] A rollback has been tried once, so the path is known to work.

## 5. Reporting a problem

If a candidate that should have been rejected was promoted, the history holds everything
needed to investigate: the candidate's body, the score it earned, the constraints it passed,
the decision that approved it and the reason given. The trace table holds the evidence
behind the score.
