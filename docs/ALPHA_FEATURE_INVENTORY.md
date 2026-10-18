# Alpha feature inventory

This is a source-grounded inventory of the Alpha reference. The configured local path `C:\Users\PREM KUMAR\Videos\alpha` was not present in this execution environment, so I fetched a separate shallow reference checkout to `%TEMP%\alpha-reference-phoenix-20261018` at commit `895a3a183cde4a8aad3ee37e0eee0d1fff94099e`. Phoenix files were edited in the Phoenix workspace only. It describes Alpha, not Phoenix parity. Alpha's own production-readiness inventory is deliberately conservative; a module or a catalog entry does not prove a live feature works.

## Top-level architecture

| Area | Implementation evidence | Notes |
|---|---|---|
| Agent backend | `backend/packages/harness/alpha/` | Python 3.12+, LangGraph-compatible runtime; FastAPI Gateway under `backend/app/gateway/`. |
| Web workspace | `frontend/src/app/`, `frontend/src/components/`, `frontend/src/lib/` | Next.js 15 / React 19 App Router, browser client of Gateway state. |
| Desktop | `electron/`, `installer/`, `recovery/` | Electron Windows shell, PowerShell installation and recovery scripts. |
| Runtime topology | `docker/`, root `Makefile`, `start.ps1`, `docs/ARCHITECTURE.md` | Nginx ingress 2026, Gateway 8001, frontend 3000, optional provisioner 8002. |
| Contracts | `contracts/`, `backend/packages/extension-api/` | Cross-component JSON contracts and extension API. |

## Feature groups and evidence

| Feature group | Source evidence | Inventory status / cautions |
|---|---|---|
| Model providers, discovery, routing, fallback and streaming | `backend/packages/harness/alpha/models/`; `backend/app/gateway/routers/models.py`; `config.example.yaml` | Broad provider catalogue and routing; catalogs are dynamic and health is point-in-time. |
| Run lifecycle, event journal, resume and cancellation | `backend/packages/harness/alpha/runtime/runs/`; `backend/app/gateway/routers/runs.py` | `docs/PRODUCTION_READINESS_INVENTORY.md` marks durable run lifecycle implemented; cross-worker and verification gaps remain by subsystem. |
| Tools and sandbox | `backend/packages/harness/alpha/tools/`, `sandbox/`; `backend/app/gateway/routers/tools.py` | Native tools plus sandbox paths; individual tool side-effect and reliability contracts vary. |
| Memory and retrieval | `backend/packages/harness/alpha/memory/`, `knowledge/`, `reasoning_bank/` | Durable and semantic features exist, but some memory/learning components remain process-local or partial. |
| Subagents, teams, swarms, groups and workforce | `backend/packages/harness/alpha/subagents/`, `swarm/`, `groups/`, `kanban/`; `backend/app/gateway/routers/subagents.py`, `swarms.py`, `bots.py`; `frontend/src/components/sections/SubagentsSection.tsx`, `WorkforceSection.tsx`, `BotOpsSection.tsx` | Real execution paths exist with partial acceptance and live-provider gaps. Swarm includes plan/decomposition, scheduler leases, worker execution, budgets, communications, event/metrics routes, and acceptance aggregation. Bot router exposes profile CRUD/lifecycle, model configuration, task routing/handoff, heartbeat, and inbox APIs. Advisory telemetry is not correctness proof. See Alpha's `backend/packages/harness/alpha/swarm/AGENTS.md` and `docs/WORKFORCE.md`. |
| MCP, A2A, plugins and skills | `backend/packages/harness/alpha/mcp/`, `protocols/`, `extensions/`, `skills/`; `backend/app/gateway/routers/a2a.py` | Multiple extension surfaces; long-running MCP has durable task ownership. Plugins execute trusted operator code. |
| Research, planning, goals and dynamic workflows | `research/`, `planning/`, `mission/`, `workflow/`, `orchestrator/` | Many separate engines; the production inventory documents partial, preview, retired and refusal-only paths. |
| Acceptance criteria and measured evidence | `backend/packages/harness/alpha/mission/acceptance.py`; `backend/packages/harness/alpha/apex/auto_acceptance.py`; `backend/packages/harness/alpha/apex/executive.py`; `backend/tests/test_apex_acceptance_evidence.py`; `backend/tests/test_apex_auto_acceptance.py` | Criteria remain unverified without measurements; duplicate/conflicting records cannot pass; trusted evidence carries provenance; supported automatic checks are narrow (bounded test receipts, artifact digests, and run-correlated exact-text/artifact readback). Free-form prose is not inferred. |
| Authentication, authorization and configuration | `backend/app/gateway/routers/auth.py`, `authz/`, `config/`; root `config.example.yaml` | Session/PAT and owner checks exist. Authorization matrix and central consequential-tool grants remain gaps. |
| Database, jobs and integrations | `backend/app/gateway/`, `persistence/`, `scheduler/`, `integrations/` | Gateway owns run lifecycle; scheduler routes work through that lifecycle. Connector-specific idempotency needs audit. |
| Observability and operations | `observability/`, `diagnostics/`, `backend/app/gateway/routers/ops.py`; `recovery/` | Health, readiness and diagnostics exist; incident dashboards/runbooks and some supervision wiring are incomplete. |
| Web UX | `frontend/src/app/`, `frontend/src/components/sections/`, `frontend/src/lib/` | Chat, history, models, tools, settings, projects, agents, skills, team ops, workforce, run inspector and diagnostics. UI must preserve unknown/error states. |
| Messaging and desktop | `backend/app/channels/`, `electron/`, `installer/`, `recovery/` | Multiple chat bridges and Windows-specific packaging/launcher behavior. |
| Testing and claims | `backend/tests/`, `frontend/src/lib/*.test.mjs`, root `tests/`, `docs/PRODUCTION_READINESS_INVENTORY.md` | Large automated suite, but passing unit tests do not establish provider/live UI or distributed-system behavior. |

The list above is a functional map, not an assertion that every advertised route is implemented. Alpha explicitly documents 478 slash-command catalog rows with only 70 bound handlers as of its inventory date; handler-less entries must be represented as unimplemented.
