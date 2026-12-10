# Live Feature Matrix (Phase 0)

Real probe evidence against the live Phoenix service, 2026-12-06 (times UTC).
Nothing in this matrix is assumed: every `works`/`broken` claim below has a
recorded command and response digest. Rows without a probe say
**not probed yet**.

## Probe environment

| Item | Value |
|---|---|
| API base | `http://127.0.0.1:8181` |
| Durable store | SurrealDB over `ws://`, `127.0.0.1:8000` (never embedded) |
| API version | `0.1.0` (from `/api/ready`) |
| Endpoint manifest | `qa/endpoint-manifest.json` - 1578 endpoints (737 GET), generated from commit `a9bb4f712317370e712e7aa9b5d985426925aa69` (2026-12-07) |
| Probe tooling | `Invoke-WebRequest -TimeoutSec 8 -UseBasicParsing` (`IW8`), `curl.exe -s -i --max-time 8` (`curl8`) |
| Write probes | Exactly one benign prompt: thread created, one `POST .../runs/stream` with `Reply with exactly: phoenix-ok`. No other writes. |
| Restarts | None by the operator of this probe. The Phoenix supervisor restarted the API on its own at 11:52:44-11:53:20 (see F-01/BUG-04). |

Status legend: **works** = probed, correct result. **partial** = responds but
degraded/inconsistent. **broken** = probed, wrong/failed result. **blocked** =
cannot proceed (config/auth/feature disabled), with reason.

## Row counts by status

| Status | Count |
|---|---|
| works | 35 |
| partial | 6 |
| broken | 3 |
| blocked | 1 |
| **total rows** | **45** |
| not probed yet | everything else in the manifest (1578 endpoints total; 38 API-surface rows A-01-A-38 plus 7 foundation rows, several reusing the same surfaces) |

## Foundation matrix (Phase 2 seed list)

| id | feature | surface | status | evidence (command + status/latency/output digest) | bug notes |
|---|---|---|---|---|---|
| F-01 | Service lifecycle | supervisor + `/api/ready` | partial | Pre-restart `IW8 GET /api/ready` -> 200, 164 ms, `{"status":"ready","version":"0.1.0","autopilot_suppressed":false}`. During the probe window the supervisor logged 3 failed health probes and restarted the API (`supervisor.log` 11:52:44 ERROR, restart at 11:53:20, pid 22724). Post-restart ready -> 200 after ~2.5 min of startup. | BUG-04, BUG-08: API became unresponsive while a chat run was in flight; startup is slow (~2.5-3 min to ready). |
| F-02 | Database | SurrealDB `127.0.0.1:8000` via API reads | works | Reads returned real rows: `GET /api/projects` -> 200 (project `prj_01a1f916...` "Security audit 2026"), `GET /api/threads` -> 200, `GET /api/runs` -> 200 (`run_01a21add-...` state `paused`). The chat run was persisted and read back after restart. | `/api/companies` store read fails (BUG-03), so the store is reachable but at least one document fails deserialization. |
| F-03 | Config | startup + admin surfaces | partial | Server boots with the operator profile. `server.log` boot warnings: `the operator profile default_model overrides the legacy default canonical=openrouter/nvidia/nemotron-3.5-lightning:free previous=Some("default-chat")` and three `a legacy eval/judge pointer does not resolve; repaired from configured model policy`. `/api/autopilot/status` -> 503 (`autonomy disabled`). | BUG-06, BUG-09: config drift is silently repaired at boot; autonomy is off. |
| F-04 | Model catalog | `GET /api/models`, `GET /api/models/providers` | partial | `/api/models` -> 200, 2363 ms, `{"models":[{"id":"default-chat",...,"provider":"openrouter","model":"nvidia/nemotron-3.5-lightning:free"...`. `/api/models/providers` -> 200, 373 ms, `[]`. | BUG-05: providers list is empty although an openrouter-backed model is configured and selected. |
| F-05 | Chat round-trip | `POST /api/threads/{thread_id}/runs/stream` | broken | Thread created 201 (11:41:45). Prompt accepted; run `run_01a24b2a-28dd-74ce-ba3b-c93f7dd15b83` persisted (started 11:43:04). SSE call never returned a terminal event to the client (hit the 120 s tool timeout, moved to background, then cancelled on restart). Read back: run `state:"failed"`, `ended_at 11:45:06`, `steps:0`, `tokens_in:0`, `tokens_out:0`, `error:"provider \`openrouter\` failed: error sending request for url (https://openrouter.ai/api/v1/chat/completions)"`, `failure_class:"model"`. Messages list contains only the user message - no assistant message. | BUG-01, BUG-02. Full lifecycle below. |
| F-06 | Auth / session | all probed routes + `GET /api/sessions/peers` | partial | Every probed route answered without credentials from localhost (no 401/403 seen), including `/api/admin`-adjacent reads only via non-admin routes. `/api/sessions/peers` -> 200, 470 ms, lists peer `QA_AGENT_CHECK` with `session_id thr_01a21d2a-...`. | Local open/principal mode works, but unauthenticated behavior from a non-local address was **not probed yet**; no auth challenge was observed to verify enforcement. |
| F-07 | Error surfaces | 404 route, 503 routes, run error reporting | partial | Unknown route `GET /api/definitely-not-a-route` -> 404, 166 ms. `curl8 GET /api/companies` -> 503 with JSON `{"detail":"The company store could not be read: storage error: invalid type: string \"2026-01-01T00:00:00Z\", expected f64 at line 1 column 1337"}`. `curl8 GET /api/autopilot/status` -> 503 `{"error":"the autopilot is not running; set [autonomy] enabled = true and restart"}`. | BUG-01, BUG-03, BUG-06: the failed chat run was not surfaced to the SSE client; status endpoints return 503 instead of a degraded 200. |

## API surface matrix (one row per probed surface)

`ms` is request latency measured client-side. `IW8` = `Invoke-WebRequest -TimeoutSec 8`.

| id | feature | surface | status | evidence (command + status/latency/output digest) | bug notes |
|---|---|---|---|---|---|
| A-01 | Liveness | `GET /api/live` | works | `IW8` -> 200, 1719 ms, `{"status":"ok"}`. Post-restart first attempt timed out at 8 s; retry -> 200, 6887 ms. | BUG-04/BUG-08: one timeout right after restart, slow retry. |
| A-02 | Readiness | `GET /api/ready` | works | `IW8` -> 200, 164 ms, `{"status":"ready","version":"0.1.0","autopilot_suppressed":false}`. | - |
| A-03 | Health | `GET /api/health` | works | `IW8` -> 200, 494 ms, `{"status":"ok","version":"0.1.0","autopilot_suppressed":false}`. Post-restart -> 200, 5891 ms. | Slow right after restart. |
| A-04 | Frontend shell | `GET /` | works | `IW8` -> 200, 2270 ms, 855 B HTML, title `Phoenix`, references 5 hashed assets. Post-restart -> 200, 5993 ms. | - |
| A-05 | Frontend asset | `GET /assets/index-BhSHrOO3.js` | works | `IW8` -> 200, 14657 ms, `text/javascript`, starts `const __vite__mapDeps=...`. | Very slow cold asset serve (14.7 s). |
| A-06 | Frontend asset | `GET /assets/react-BZlvuJRE.js` | works | `IW8` -> 200, 3289 ms, `text/javascript`, React runtime. | - |
| A-07 | Frontend asset | `GET /assets/markdown-DdErGi_o.js` | works | `IW8` -> 200, 1586 ms, `text/javascript`. | - |
| A-08 | Frontend asset | `GET /assets/icons-BD3ECyVq.js` | works | `IW8` -> 200, 1311 ms, `text/javascript`, lucide-react v0.475.0. | - |
| A-09 | Frontend asset | `GET /assets/index-DNY_evK9.css` | works | `IW8` -> 200, 1128 ms, `text/css`, 190px `.lion-pet-shell` rule. | - |
| A-10 | Web manifest | `GET /manifest.webmanifest` | works | `IW8` -> 200, 212 ms, `application/manifest+json`. | - |
| A-11 | Model catalog list | `GET /api/models` | works | `IW8` -> 200, 2363 ms, returns `default-chat` -> `openrouter/nvidia/nemotron-3.5-lightning:free`. | - |
| A-12 | Model providers | `GET /api/models/providers` | partial | `IW8` -> 200, 373 ms, body `[]`. | BUG-05. |
| A-13 | Workforce bots | `GET /api/bots` | works | `IW8` -> 200, 922 ms, `{"bots":[{"id":"f0680e8c-...","name":"copywriter",...}]}`. | - |
| A-14 | Projects | `GET /api/projects` | works | `IW8` -> 200, 969 ms, `{"data":[{"id":"prj_01a1f916...","name":"Security audit 2026"...}]}`. | - |
| A-15 | Companies | `GET /api/companies` | broken | `IW8` -> 503, 1089 ms. `curl8` -> 503 body `{"detail":"The company store could not be read: storage error: invalid type: string \"2026-01-01T00:00:00Z\", expected f64 at line 1 column 1337"}`. | BUG-03. |
| A-16 | Tasks | `GET /api/tasks` | works | `IW8` -> 200, 317 ms, `{"data":[]}`. | - |
| A-17 | Agents | `GET /api/agents` | works | `IW8` -> 200, 376 ms, `{"data":[{"id":"general","role":"general","execution_enabled":false...}]}`. | - |
| A-18 | Runs list | `GET /api/runs` | works | `IW8` -> 200, 966 ms, returns persisted runs incl. `run_01a21add-...` state `paused`. | - |
| A-19 | Threads list | `GET /api/threads` | works | `IW8` -> 200, 317 ms, `{"data":[{"id":"thr_01a24687...","title":"Reply with exactly: phoenix-ok"...}]}`. | - |
| A-20 | Approvals | `GET /api/approvals` | works | `IW8` -> 200, 249 ms, `{"data":[]}`. | - |
| A-21 | Audit log | `GET /api/audit` | works | `IW8` -> 200, 5153 ms, returns audit rows (`seq:41`, kind `agent_run`). | Slow (5.2 s). |
| A-22 | Session peers | `GET /api/sessions/peers` | works | `IW8` -> 200, 470 ms, `{"peers":[{"name":"QA_AGENT_CHECK","session_id":"thr_01a21d2a..."}]}`. | - |
| A-23 | Self status | `GET /api/self/status` | works | `IW8` -> 200, 521 ms, `{"efficacy":{...},"latest_improv...`. | - |
| A-24 | APEX status | `GET /api/apex/status` | works | `IW8` -> 200, 2069 ms, `{"schema":"phoenix.apex.status.v1","contract":{"available":true...`. | - |
| A-25 | Autonomy status | `GET /api/autonomy/status` | works | `IW8` -> 200, 763 ms, `{"sentinel":"idle","last_run":null,"signals_total":0...}`. | - |
| A-26 | Autopilot status | `GET /api/autopilot/status` | blocked | `IW8` -> 503, 1188 ms. `curl8` -> 503 `{"error":"the autopilot is not running; set [autonomy] enabled = true and restart"}`. | BUG-06: blocked by config; 503 instead of a 200 disabled-status payload. |
| A-27 | Channels | `GET /api/channels` | works | `IW8` -> 200, 1308 ms, `{"channels":[],"count":0}`. | - |
| A-28 | Commands | `GET /api/commands` | works | `IW8` -> 200, 1557 ms, `{"enabled":true,"path":"C:\\ProgramData\\phoenix\\commands.toml","commands":[...]}`. | - |
| A-29 | Goals | `GET /api/goals` | works | `IW8` -> 200, 863 ms, returns seeded goal `goal_01a1f919...` state `planning`. | - |
| A-30 | Scheduled jobs | `GET /api/scheduled-jobs` | works | `IW8` -> 200, 508 ms, returns job `always-on-weekly-audit`. | - |
| A-31 | 404 surface | `GET /api/definitely-not-a-route` | works | `IW8` -> 404, 166 ms. | - |
| A-32 | Thread detail | `GET /api/threads/{id}` | works | `IW8` -> 200, 2351 ms, returns thread `phase0 live probe` created at 11:41:45. | - |
| A-33 | Thread runs | `GET /api/threads/{id}/runs` | works | `IW8` -> 200, 805 ms, returns the failed run with `failure_class:"model"`. | Readback works; the run itself failed (F-05). |
| A-34 | Thread messages | `GET /api/threads/{id}/messages` | works | `IW8` -> 200, 1263 ms, one user message `Reply with exactly: phoenix-ok`. | No assistant message persisted. |
| A-35 | Run detail | `GET /api/runs/{run_id}` | works | `curl8` -> 200, full run record (`state:"failed"`, `steps:0`, error provider openrouter). | - |
| A-36 | Run messages | `GET /api/runs/{run_id}/messages` | works | `curl8` -> 200, `{"data":[{...user message...}]}` only. | - |
| A-37 | Thread create | `POST /api/threads` | works | `IW8 POST {"title":"phase0 live probe","workspace":"..."}` -> 201, 1519 ms, `{"id":"thr_01a24b28-f5e8-73cd-ac00-a310fd86956b",...}`. | - |
| A-38 | Chat stream | `POST /api/threads/{id}/runs/stream` | broken | `IW8 POST {"content":"Reply with exactly: phoenix-ok"} -TimeoutSec 90` -> no terminal response within 120 s; the run record later shows `failed` with provider error. | BUG-01/BUG-02. |

Other probed/known surfaces not in the table above: none. Every remaining
manifest route (1578 total) is **not probed yet**.

Re-probe note (2026-12-10): read-only GETs reproduced A-01-A-03, A-12, A-15
and A-26 unchanged. F-05/A-38 (chat stream) and F-06 (non-local auth) were
not re-probed; they require a write probe and a non-local probe respectively.
Hashed asset filenames in A-05-A-09 are as served on 2026-12-06; the current
`frontend/dist` build uses `index-BoAKXjq1.js`, `react-BWWuGPXb.js`,
`markdown-vICcHIAu.js`, `icons-BMBoWkNN.js` and `index-UbODwt1I.css`.

## Prompt lifecycle (F-05 / A-38)

Single benign prompt: `Reply with exactly: phoenix-ok`.

| Step | Result | Evidence |
|---|---|---|
| Thread created | OK, 201 | 11:41:45.321, `thr_01a24b28-f5e8-73cd-ac00-a310fd86956b` |
| Prompt submitted | Accepted by the stream route | 11:43:03.615 user message persisted; 11:43:04.678 run `run_01a24b2a-28dd-74ce-ba3b-c93f7dd15b83` started |
| Turn executing | Warnings only | `server.log` 11:43:01 memory embedder fallback; 11:43:12 `memory retrieval exceeded the 1500 ms turn budget`; 11:43:18 `model ... has no verified tool calling capability` |
| Response received | **No** | SSE connection never delivered a terminal event; client hit the 120 s tool timeout |
| Run persisted | OK (readback) | `state:"failed"`, `ended_at 11:45:06.791`, `steps:0`, `tokens_in:0`, `tokens_out:0`, `error:"provider \`openrouter\` failed: error sending request for url (https://openrouter.ai/api/v1/chat/completions)"`, `failure_class:"model"` |
| Assistant message persisted | **No** | `/api/threads/{id}/messages` and `/api/runs/{run_id}/messages` return only the user message |

Causality note: the API became unresponsive during this window and the
supervisor restarted it. The correlation is exact in time, but this probe does
not establish whether the hung stream caused the unresponsiveness or both share
a cause.

## Log evidence (after the probes)

`server.log`: **no panic lines** at all; no `ERROR` lines between 11:40 and
12:00. Warnings attributable to the chat run, verbatim:

```
2026-12-06T11:43:01.979395Z WARN phoenix_memory_types::embedder: no local/remote embedding model configured; falling back to HashingEmbedder (semantic HNSW/DISKANN recall will use deterministic token hashing)
2026-12-06T11:43:12.375950Z WARN phoenix_agent: memory retrieval exceeded the 1500 ms turn budget; continuing without retrieved context
2026-12-06T11:43:18.947814Z WARN phoenix_models::capabilities: model `openrouter/nvidia/nemotron-3.5-lightning:free` has no verified tool calling capability; the operator may confirm it in the model configuration or enable strict mode to refuse it model=openrouter/nvidia/nemotron-3.5-lightning:free capability="tool calling"
```

`supervisor.log`, verbatim:

```
2026-12-06T11:44:12.133777Z WARN phoenix_supervisor::supervisor: the server did not answer the health probe state="unreachable" detail=error sending request for url (http://127.0.0.1:8181/api/ready) streak=1
2026-12-06T11:46:06.103631Z WARN phoenix_supervisor::supervisor: the server did not answer the health probe state="unreachable" detail=error sending request for url (http://127.0.0.1:8181/api/ready) streak=1
2026-12-06T11:46:55.097258Z WARN phoenix_supervisor::supervisor: the server did not answer the health probe state="unreachable" detail=error sending request for url (http://127.0.0.1:8181/api/ready) streak=2
2026-12-06T11:52:41.242658Z WARN phoenix_supervisor::supervisor: the server did not answer the health probe state="unreachable" detail=error sending request for url (http://127.0.0.1:8181/api/ready) streak=3
2026-12-06T11:52:44.282180Z ERROR phoenix_supervisor::supervisor: the server stopped answering and is being restarted detail=error sending request for url (http://127.0.0.1:8181/api/ready)
2026-12-06T11:53:20.601894Z INFO phoenix_supervisor::supervisor: the server was started pid=Some(22724) attempt=1
```

## Discovered bugs (fix ladder input)

| id | severity | bug | evidence | suspected area |
|---|---|---|---|---|
| BUG-01 | S2 high | Chat stream never delivers a terminal event to the client; the client hangs until timeout even though the run ends `failed` ~2 min in. | F-05/A-38: no SSE terminal event; run ended 11:45:06 failed; only the user message persisted. | `stream_message` / `execute_turn_stream_cancellable` error path, `crates/hosts/phoenix-api/src/lib.rs:6081+` |
| BUG-02 | S2 high | Default model provider call fails: `error sending request for url (https://openrouter.ai/api/v1/chat/completions)`. Chat cannot complete. | Run record error + `failure_class:"model"`. | Provider transport/credentials/egress; model `openrouter/nvidia/nemotron-3.5-lightning:free` |
| BUG-03 | S2 high | `/api/companies` -> 503: company store document fails deserialization (`invalid type: string "2026-01-01T00:00:00Z", expected f64`). | `curl8 /api/companies` body quoted in F-07/A-15. | Company OS SurrealDB document schema vs Rust row type (`phoenix-storage-company-repos`) |
| BUG-04 | S1 critical | API becomes unresponsive and is restarted by the supervisor; service outage of ~10 min (11:44-11:57 ready). | `supervisor.log` streak 1-3 and restart ERROR; `/api/ready` unreachable; post-restart `/api/live` first probe timeout. | Runtime event loop / blocking stream path; needs profiling - not established |
| BUG-05 | S3 medium | `/api/models/providers` returns `[]` while `/api/models` serves an openrouter-backed model. | A-12 vs A-11. | Model catalog/provider registry |
| BUG-06 | S3 medium | `/api/autopilot/status` returns 503 when autonomy is disabled instead of a 200 status payload. | A-26 body. | `phoenix-api-cognitive/src/cognitive/autopilot.rs:50-59` |
| BUG-07 | S3 medium | Chat turn degrades: memory retrieval over the 1500 ms budget, HashingEmbedder fallback (no embedding model configured). | server.log warnings quoted above. | Memory/embedder config |
| BUG-08 | S4 low | Slow startup (~2.5-3 min to ready) and 5-7 s first responses after restart; one 8 s timeout on `/api/live`. | F-01, A-01, A-03. | Startup warm-up |
| BUG-09 | S4 low | Config drift repaired at boot: legacy eval/judge pointers do not resolve; `default_model` overrides legacy default. | server.log boot warnings. | Operator profile / model authority |
| BUG-10 | S4 low | Default model has no verified tool-calling capability. | server.log 11:43:18 warning. | Model configuration |
