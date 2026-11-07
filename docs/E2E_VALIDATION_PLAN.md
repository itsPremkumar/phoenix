# Phoenix — "Real Working Agent" Validation & Repair Plan

**Goal:** turn the merged main branch into a **live, working AI agent**: boot it locally, drive prompts through it one by one, verify every observable, and repair whatever fails — until the full ladder is green and stays green across a restart.

**Working definition of done (DoD):**
1. `phoenix doctor` reports a clean configuration.
2. `phoenix serve` boots; `/api/live` → 200, `/api/ready` → `ready`.
3. The plugin capability census is healthy (every enabled plugin activated, no missing providers).
4. `scripts/e2e-smoke.sh` passes end to end (model catalog, streamed turn, transcript, journal, memory, goals, cancel).
5. The **prompt ladder L1–L11** (below) passes one prompt at a time.
6. A service restart preserves state (threads, memory, schedule, audit) and the ladder still passes.

---

## 0. Operator prerequisites (one-time, needs you)

| # | What | Why | Options |
|---|---|---|---|
| 1 | **Model provider key** | Nothing is an "AI agent" without a live model round-trip | `OPENROUTER_API_KEY` (default provider), or Anthropic/OpenAI-compatible/Cerebras key, or a local Ollama (`base_url` override, no key) |
| 2 | **GitHub token** (optional, stage L9-GH) | The superagent GitHub source → ticket → PR loop | A `gh` login with a repo the agent account can push to; can be skipped — L9 has a GitHub-free variant via the webhook source |
| 3 | Nothing else | SurrealDB is embedded (SurrealKV, `phoenix.surrealdb/`); server binds loopback | — |

Keys go in the environment (`api_key_env` in `llm.yaml`), never in files.

---

## 1. Stage ladder (drive one stage at a time; fix before advancing)

### Stage 0 — Configuration truth: `phoenix doctor`
- Run `cargo build -p phoenix-cli` once (warm target), then `phoenix doctor`.
- **Pass:** config merges, providers resolve, model catalog non-empty, storage path writable, no schema complaints.
- **Likely failures & fixes:** missing `llm.yaml` fields vs `llm.schema.json` → repair config; `api_key_env` unset → export before starting; storage dir locked by a stale process → kill and retry.

### Stage 1 — Boot & readiness
- `phoenix serve` (or the existing service path) → poll `GET /api/live` and `GET /api/ready`.
- **Pass:** live 200; ready `{"status":"ready"}`; server log shows SurrealDB opened + schema applied.
- **Watch for:** port 8181 conflicts; storage migration errors; config-driven restart loops.

### Stage 2 — Capability census
- `GET /api/plugins` + `GET /api/models` + scheduler/sources status.
- **Pass:** every enabled plugin reports activated/ready (not just registered); the seams used by the agent (`models.adapter`, `storage.primary`, `agent.runtime`, `tools.registry`) each have exactly one provider; superagent + its sources enabled.
- This is the AGENTS.md rule made operational: a registered row is not proof of wiring — check readiness state, not presence.

### Stage 3 — Model round-trip (the "it's alive" gate)
- Set the provider key env; run `phoenix exec "Reply with exactly: PHOENIX-OK"`.
- **Pass:** the reply text comes back through the real provider; usage recorded.
- **Likely failures:** 401 (key/env name), model id mismatch vs provider catalog, timeout/budget too tight, proxy interference (the supervisor already bypasses proxies for loopback — check the provider call path too).

### Stage 4 — The automated harness
- `./scripts/e2e-smoke.sh` (needs the running server + key). It already exercises: health, catalog, thread create, **streamed SSE turn**, transcript persistence, run journal, memory, goals/tasks, cancel.
- **Pass:** all its `check` lines PASS. Any FAIL → fix protocol below, re-run until clean. Extend the script rather than replacing it.

### Stage 5 — The one-by-one prompt ladder (L1–L11)
Drive each prompt **as its own turn** (CLI `exec` for one-shots, `POST /api/threads/{id}/messages` for conversation continuity). After each, verify the observable, then move on. Nothing is "done" because the model said so — check the durable artifact.

| # | Prompt (sent one by one) | Expected observable | How to verify | Proves |
|---|---|---|---|---|
| L1 | `Reply with exactly: PHOENIX-OK` | Exact text, one turn | Response body + transcript row | Model round-trip, streaming, transcript |
| L2 | `Create hello.txt containing "phoenix" in the workspace, then read it back and tell me its byte size` | File exists with exact content; size reported | File on disk + tool ledger entry | Filesystem tool + path jail + bounded output |
| L3 | `Run echo phoenix-shell-ok and tell me the exit code` | Command ran; exit code 0 reported | Invocation ledger + execpolicy log | Shell tool + exec policy + sandbox on Windows |
| L4 | `Write a 3-line Python script that prints the square of 7, run it, and show me the output` | Script exists, ran, output `49` | File + ledger + transcript steps | Multi-step agent loop, checkpointing, honest reporting |
| L5 | `Remember: my favorite number is 42.` → **new turn:** `What is my favorite number?` | Second turn answers 42 | Memory records + new-turn reply | Memory write + recall across turns |
| L6 | `Create a task "Validate the panel" on the board and move it to in-progress` | Board/card state changed | Board API/CLI (`phoenix board list`) | Goals/tasks tools, durable board state |
| L7 | Schedule `Say the scheduled prompt fired` one minute out (via the automations/cron surface) | Scheduler fires on time; turn appears; journal records it | Schedule repo + journal + transcript | Durable scheduler, at-most-once claims |
| L8 | `Use a subagent to list the top-level files of the workspace and summarize them` | Child run spawned, lineage recorded, summary returned | Runs API (children) + subagent records | Delegation, bounded child runs |
| L9 | Superagent explicit request: `@<agent> Add a line to docs/TODO.md saying the superagent is alive` (via webhook/GitHub source) | Ack reply; ticket opens; worktree; change made; PR or report | `superagent_*` tables: trigger→ticket→assignment→report; worktree dir exists | The full Trigger→Eval→Mandate→Ticket→Executor→Channel loop |
| L10 | Ask for an action gated by capabilities/approval (e.g. a write outside the jail, or an auto-merge) | Ticket enters `person/approval`; **deny** ends stopped; **approve** unlocks and completes | Approval API + ticket stage + audit | Capability two-sided enforcement, human approval lane |
| L11 | Force a budget/turn cap on a long task | Bounded stop; honest blocked/failed report; no runaway | Budget fields on run/ticket + report state | Budgets enforced host-side, honest reporting |

### Stage 6 — Restart persistence + always-on posture
- Stop the server; start again; verify threads/memory/schedule/audit survive; re-run `e2e-smoke.sh`.
- Enable the hourly supervisor self-check; verify e-stop/breaker surfaces on the overview.

---

## 2. Fix protocol (for every red check)

1. **Capture** — the exact command, the response/log tail, the DB row (or absence). One red check = one evidence bundle.
2. **Isolate the layer** — in order: config → model provider (auth/id/network) → host/plugins (activation, seams) → tool/policy layer → storage (schema/decode) → frontend (UI only after backend proves the data).
3. **Minimal fix** at the offending layer; no drive-by refactors; AGENTS.md rules hold (serde defaults, additive, no weakened tests).
4. **Regression-proof it** — every fix lands with a test that fails without it (unit, or a new line in `e2e-smoke.sh`).
5. **Re-run from the top of the current stage** (not just the fixed check) before advancing.
6. **Commit per green stage** on main, explicit paths, message naming the stage + the fix.

### Failure playbook (most probable, from the code's own seams)

| Symptom | Layer | First fix |
|---|---|---|
| 401/403 from provider | `llm.yaml` key/env | Match `api_key_env` name; export before `serve`; check proxy vars |
| `default-chat` model missing / 404 model | Model catalog vs provider | Align model id in `llm.yaml` with the provider's real catalog |
| `/api/ready` never ready | Storage/migrations | Read server log for schema/migration error; check `phoenix.surrealdb/` lock |
| Plugin listed but not activated | Missing seam provider / config disabled | `GET /api/plugins` error fields name the missing provider; enable or provide it |
| Shell tool refuses everything on Windows | Exec policy/sandbox backend | Relax to the documented Windows policy set; log the refusing rule |
| L5 memory blank | Memory write vs recall scoping (owner/workspace) | Verify record's owner scope matches the asking principal |
| L7 never fires | Scheduler claims/timezone | Check `superagent_*`/job rows: claimed? due computed in UTC? |
| L9 no ticket | Gate admission (allowed list/mention) | Check trigger disposition + gate code — the gate is deterministic; fix the allowlist, not the code |
| Streamed turn hangs | SSE/proxy buffering | Confirm loopback bind + no proxy env on the client |

---

## 3. Execution logistics

- **I drive** every stage: build, boot, run each prompt, capture evidence, apply fixes, add regression tests, commit per green stage (on main, explicit paths).
- **You provide** (only what machines can't): the provider key at Stage 3, the GitHub token if we do L9-GH, and hands-on approval at L10 (that's the feature being tested).
- **Suspension rule:** if a stage needs a decision only you can make (e.g. which provider, or accepting a behavior change), I stop that lane and continue with stages that don't need it.

## 4. Order of work

```
S0 doctor → S1 boot → S2 census → S3 model round-trip → S4 smoke script
→ L1 → L2 → L3 → L4 → L5 → L6 → L7 → L8 → L9 → L10 → L11 → S6 restart persistence
```
Each stage's fixes commit separately; the ladder is re-runnable at any time via `e2e-smoke.sh` + the L-checks.
