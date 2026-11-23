# Phoenix — Full Duplication Analysis (Backend + Frontend + Config + Database)

> Complete analysis of every type of duplication found in the Phoenix project.
> Project root: `C:\Users\PREM KUMAR\Videos\phoenix`
> Generated: 2026-11-22
> All findings include exact `file:line` references. No files were modified.
>
> **Classification legend**
> - **[INTENTIONAL MIRROR]** — documented duplicate that must be kept in sync
> - **[ACCIDENTAL COPY-PASTE]** — duplicated logic/data that drifted or can drift
> - **[DIVERGED DUPLICATE]** — copies that no longer agree (active bug risk)
> - **[ORPHAN / DEAD COPY]** — unused duplicate that should be deleted

---

## Table of Contents

1. [Executive Summary — Top 15 Duplications](#1-executive-summary--top-15-duplications)
2. [Backend — Mirror / Duplicate Crates](#2-backend--mirror--duplicate-crates)
3. [Backend — Duplicate Constants](#3-backend--duplicate-constants)
4. [Backend — Duplicate Functions / Logic](#4-backend--duplicate-functions--logic)
5. [Backend — Duplicate Types / Structs](#5-backend--duplicate-types--structs)
6. [Config File Duplication & Conflicts](#6-config-file-duplication--conflicts)
7. [Seed Data Duplication](#7-seed-data-duplication)
8. [Database Schema Duplication](#8-database-schema-duplication)
9. [Model / Catalog Data Duplication](#9-model--catalog-data-duplication)
10. [Frontend — Enum / Catalog Mirrors](#10-frontend--enum--catalog-mirrors)
11. [Frontend — Constants, Types, Utilities, Routes, UI Text](#11-frontend--constants-types-utilities-routes-ui-text)
12. [Cross-Layer Duplication (Frontend ↔ Backend)](#12-cross-layer-duplication-frontend--backend)
13. [Deploy / Scripts / CI Duplication](#13-deploy--scripts--ci-duplication)
14. [Test Fixture Duplication](#14-test-fixture-duplication)
15. [Prior Audits Already in the Repo](#15-prior-audits-already-in-the-repo)
16. [Risk-Ranked Consolidation Roadmap](#16-risk-ranked-consolidation-roadmap)

---

## 1. Executive Summary — Top 15 Duplications

| # | Finding | Lines / Scope | Type | Severity |
|---|---|---|---|---|
| 1 | `phoenix-api/src/routes/parity/` ⇄ `phoenix-api-parity/src/routes/` — 32 files, 33,121 lines, 98.2% identical | ~33,100 | INTENTIONAL MIRROR | **CRITICAL** |
| 2 | `phoenix-api` ⇄ `phoenix-api-kernel` — 5 orphan near-identical files (`auth.rs` 705 ln differs by 1 line, `ownership.rs`/`workflow_executor.rs` byte-identical) | ~1,585 | ORPHAN / DEAD COPY | HIGH (easy win) |
| 3 | `config/evolution/defaults.toml` — 11 of 16 values stale vs `phoenix.toml` + Rust defaults (3 copies of one config) | 16 settings | DIVERGED | HIGH |
| 4 | Six+ mutually exclusive model catalogs (`phoenix.toml`, `llm.yaml`, `llm.example.yaml`, `.phoenix-agent-run.toml`, `deploy/production.toml`, seed JSON/SURQL, compiled `model_catalog.yaml`) | 100s of models | DIVERGED | HIGH |
| 5 | Config-home path resolution — same `PHOENIX_HOME → APPDATA → XDG → HOME` chain in one file 2× plus ~10 crates | ~12 copies | ACCIDENTAL | HIGH |
| 6 | Secret/password reference resolution (`env:`, `file:`, `${VAR}`) — 5 implementations | 5 | ACCIDENTAL | HIGH |
| 7 | SSRF / private-IP checks — 4 implementations; sensitive-param lists — 5 catalogs | 4 + 5 | ACCIDENTAL | HIGH |
| 8 | Constants duplicated: Nostr relays ×3, Ollama URL ×10+, `phoenix` ns/db ×10+, `root` ×8+, ports 8181/8000/8743, MDNS type ×2 | dozens | MIXED | HIGH |
| 9 | Frontend: 42 view IDs declared in **5 places** (union, tabs array, `WORKSPACE_VIEW_IDS`, ChatView imports, ChatView ternary) | 42 × 5 | INTENTIONAL MIRROR (test-pinned) | HIGH |
| 10 | Frontend: Kanban — 3 TS vocabularies + 3 Rust vocabularies, with real `todo` vs `backlog` / `review` vs `in_review` mismatches | 6 | DIVERGED | HIGH |
| 11 | Frontend: ~30 copies of `optStr`/`optNum`/`optBool`/`record`/`countMap` despite `api-envelope.ts` existing | ~30 | ACCIDENTAL | MEDIUM |
| 12 | Seed data: 8 `.surql` files + 20+ JSON/MD templates carry the same payloads in two formats; only `.surql` imported | 20+ | MIRROR | MEDIUM |
| 13 | Database schema: 264 `DEFINE TABLE` statements in Rust constants + SQLite test schema mirror; `phoenix_project_*` defined twice (SCHEMAFULL + SCHEMALESS) | 264+ | MIXED | MEDIUM |
| 14 | `deploy/Dockerfile` and `Dockerfile.production` byte-identical; version numbers (4.0.1 / 24.21.0 / 1.99.1 / 11.25.0) 5–8 copies each | 4 files | ACCIDENTAL | LOW-MED |
| 15 | Frontend `KanbanSection.tsx` — entire card-edit form duplicated within one file (`:1434-1457` vs `:2026-2042`, placeholders at `:1760-2186` vs `:2146-2186`) | ~150 ln | ACCIDENTAL | MEDIUM |

---

## 2. Backend — Mirror / Duplicate Crates

### 2a. `phoenix-api` ⇄ `phoenix-api-parity` — 33,121 mirrored lines (98.2% identical)

- Source: `crates/hosts/phoenix-api/src/routes/parity/*.rs`
- Mirror: `crates/hosts/phoenix-api-parity/src/routes/*.rs`
- All 32 route files have a 1:1 counterpart.

| File | api lines | parity lines | identical | % |
|---|---:|---:|---:|---:|
| `completion_engine.rs` | 2480 | 2480 | 2479 | 100% |
| `peer_delivery.rs` | 522 | 522 | 522 | 100% |
| `peer_github.rs` | 356 | 356 | 356 | 100% |
| `peer_invite.rs` | 377 | 377 | 377 | 100% |
| `peer_pairing_throttle.rs` | 501 | 501 | 501 | 100% |
| `mod.rs` | 404 | 404 | 403 | 99.8% |
| `peer_network.rs` | 3953 | 3953 | 3922 | 99.2% |
| `peer_discovery.rs` | 916 | 967 | 911 | 99.5% |
| `channels_ext.rs` | 1444 | 1444 | 1424 | 98.6% |
| `completion.rs` | 4260 | 4260 | 4203 | 98.7% |
| `surfaces.rs` | 3124 | 3124 | 3062 | 98.0% |
| `projects.rs` | 1906 | 1906 | 1860 | 97.6% |
| `office.rs` | 1812 | 1812 | 1746 | 96.4% |
| `company_ops.rs` | 1128 | 1128 | 1086 | 96.3% |
| `tail.rs` | 1125 | 1125 | 1076 | 95.6% |
| (17 more files) | — | — | — | 94–99% |

**Total: 33,121 lines; 32,526 identical (98.2%).** Byte-identical (MD5): `peer_github.rs`, `peer_invite.rs`, `peer_pairing_throttle.rs`, `peer_delivery.rs`.

Only real difference is mechanical path rewrite: `use crate::AppState;` → `use phoenix_api::AppState;`, `crate::api_error(...)` → `phoenix_api::api_error(...)`, etc. (verified by diff on `surfaces.rs`: 62 insertions / 62 deletions, all path prefixes).

`phoenix-api-parity/src/lib.rs:1-5` documents this as intentional: *"Extracted from phoenix-api to compile as a separate crate. Every route is verbatim from the original `routes/parity` module — same paths, same payloads, same response contract."* **Still the single biggest maintenance hazard: any bug fix must be applied twice.**

### 2b. `phoenix-api` ⇄ `phoenix-api-kernel` — 5 orphan near-identical files

`phoenix-api/src/lib.rs:10,25,27,29` re-exports from the kernel (`pub use phoenix_api_kernel::{auth, ownership};` etc.) and declares no local `mod auth;` — so the local files are **never compiled**:

| `phoenix-api/src/...` | lines | kernel counterpart | identical |
|---|---:|---|---:|
| `auth.rs` | 705 | `phoenix-api-kernel/src/auth.rs` | 99.9% (diff = 1 line) |
| `background_jobs.rs` | 199 | same basename | 98.5% |
| `http_security.rs` | 111 | same basename | 99.1% |
| `ownership.rs` | 171 | same basename | **100% byte-identical** |
| `workflow_executor.rs` | 399 | same basename | **100% byte-identical** |

Also `lib.rs` 9,594 lines exists on both sides. `SIGNING_KEY_KV = "auth.signing_key"` appears at both `auth.rs:15`. **Verdict: copy-paste residue; safe to delete 5 local copies.**

### 2c. `phoenix-web` ⇄ `phoenix-brain-agent/src/tools` — parallel implementations

Overlapping filenames (`archive.rs`, `extract.rs`, `fetch.rs`, `http.rs`, `sitemap.rs`, `web_search.rs`) but only 14.9–26.2% line overlap: `archive.rs` 261 vs 64 ln (14.9%), `sitemap.rs` 225 vs 124 (19.6%), `fetch.rs` 365 vs 78 (21.4%), `extract.rs` 835 vs 69 (23.4%), `web_search.rs` 279 vs 390 (24%), `http.rs` 720 vs 333 (26.2%). Concepts duplicated, implementations differ — see §4c/§4d for the shared helpers.

### 2d. Other

- `phoenix-voice` exists as a real crate (`crates/plugins/tools/phoenix-voice/`, lib.rs 705 ln) and a 57-line test-only stub under `tests/cfg/crates/phoenix-voice/`.
- `crates/kernel/phoenix-arch-tests/baselines/g18-concern-stores.json` and `g19-concern-vocabularies.json` are byte-identical.

---

## 3. Backend — Duplicate Constants

| Constant / value | Locations | Note |
|---|---|---|
| **Nostr relays** (4 URLs) | `phoenix-config/src/lib.rs:171-174`; `phoenix-link/src/lib.rs:31-35` (`DEFAULT_RELAYS`); `phoenix.toml:1144` | triplicate |
| **Ollama URL** | declared `phoenix-config/src/lib.rs:4279` (`OLLAMA_BASE_URL`); hardcoded again `:3094`, `:6433`; `phoenix-cli/ops/onboard.rs:87,584,646`; `phoenix.toml:19`; `llm.example.yaml:76`; `parity/surfaces.rs:2173`; brain-agent `provider/factory.rs:847,1083,1568` | 10+ copies, inconsistent (`127.0.0.1` vs `localhost`, with/without `/v1`) |
| **Port 8181** | `phoenix-config/lib.rs:4438` (`default_port`), test `:6827`; `phoenix-cli/server/tray.rs:68`; `phoenix-cli/ops/doctor.rs:927`; `phoenix.toml:120`; `llm.yaml:54`/`llm.example.yaml:59` (HTTP-Referer); `parity/peer_delivery.rs:460,489` | |
| **Port 8000** | `phoenix-config/lib.rs:821` (`default_service_store_bind`); `phoenix-cli/server/store.rs:204`; `phoenix-voice/lib.rs:55,96`; `phoenix-storage-surrealdb/config.rs:141,325,336,405,413`; brain-agent `shim/config/types.rs:1841` | |
| **`MDNS_SERVICE_TYPE`** = `"_alpha._tcp.local."` | `phoenix-api-kernel/src/lib.rs:59`; **redefined** `phoenix-api-parity/.../peer_discovery.rs:16` | duplicate definition |
| **`DISCOVERY_PORT`** = 8743 | `phoenix-api-kernel/src/lib.rs:58`; **redefined** `phoenix-api-parity/.../peer_discovery.rs:8` | duplicate definition |
| **`SIGNING_KEY_KV`** = `"auth.signing_key"` | `phoenix-api/src/auth.rs:15`, `phoenix-api-kernel/src/auth.rs:15` | orphan copy |
| **Frontend URL** | `DEFAULT_UI_URL = "http://127.0.0.1:3000"` at `phoenix-cli/server/tray.rs:27`; literal again at `phoenix-api/src/lib.rs:1200`; CORS at `http_security.rs:69,72` (both copies) | + 2 separate `frontend_url()` functions (§4h) |
| **Namespace/database `"phoenix"`** | `phoenix-storage-surrealdb/config.rs:223-229`; `phoenix.toml:184-185`; `durable-plugin/plugin.rs:35`; `storage-surrealdb/compat/store/mod.rs:236-237`; `backup/mod.rs:378,407`; `memory/letta/config.rs:51-52`; `evolution/registry.rs:587`; `phoenix-swarm/config.rs:39`; `phoenix-plugins/host.rs:995` | 10+ sites. `phoenix-config/lib.rs:4481` correctly *reuses* `DatabaseSettings` — the pattern to follow |
| **User `"root"`** | `phoenix.toml:198,206,1121`; `surreal_sidecar.rs:188`; `store.rs:207`; `storage-surrealdb/config.rs:364,408`; `durable-core/lib.rs:57`; `durable-core/storage.rs:51` | 8+ sites |
| **`MAX_RESPONSE_BYTES`** | 11 definitions, different values: `parity/peer_delivery.rs:16`=512 KB, `parity/peer_github.rs:6`=1 MB, `phoenix-web/http.rs:17`=8 MB, `web_extract.rs:5`=4 MB, `phoenix-plugins/declarative.rs:11`=256 KB, `embeddings.rs:8`=8 MB, `model_catalog/fetch.rs:14`=8 MB, `prime_inference.rs:19`=2 MB, `phoenix-multimodal/audio.rs:11`=32 MB | same name, different semantics |
| **`COLUMNS`** = `["backlog","in_progress","review","done"]` | `parity/company_ops.rs:31`, `parity/office.rs:34` (+ both parity mirrors) | 4 copies |
| **Sensitive-param lists** | `phoenix-web/url_policy.rs:9-20` (`SECRET_PARAM_NAMES` 10); `parity/mcp_ext.rs:30` (5); `phoenix-sanitization/redact.rs:1-14` (12); brain-agent `shim/utils/sanitize.rs:11-33`; `phoenix-security/redact.rs:19-30` | 5 overlapping catalogs |
| **`STOPWORDS`** | `parity/completion_engine.rs:77` + mirror; `graph-engine/extract.rs:36`; `memory/elaborator.rs:21`; `subagents/planner.rs:48`; `graph-engine/search.rs:22` | 6 copies |
| **`REDACTED`** = `"[redacted]"` / `"[REDACTED]"` | `phoenix-sanitization/redact.rs:18`, `phoenix-security/redact.rs:4`, `phoenix-notify/payload.rs:11`, `phoenix-lane/control.rs:15` | 4 copies, 2 casings |
| **`GEMINI_BASE_URL`** | brain-agent `provider/gemini.rs:13`, `tools/analyze_image.rs:6`, `analyze_video.rs:6`, `generate_image.rs:5` | 4 copies |
| **`DEFAULT_CONTEXT_LIMIT`** = 128_000 | `provider-types/canonical/models_dev.rs:9`, `provider-types/model.rs:11`, (+ memory_tools.rs:25 = 8, different meaning) | 3 |
| **`LOGIN_CANCELLED`** / **`REFRESH_TIMEOUT_MS`** = 8_000 | agent-ai oauth: `anthropic.rs:17,21`, `github_copilot.rs:19,22`, `openai_codex.rs:22,25`, `xai.rs:17,18` | 4 each |

---

## 4. Backend — Duplicate Functions / Logic

### 4a. Config-home path resolution — ~12 copies

Two near-identical chains inside one file:
- `phoenix-config/src/lib.rs:1688-1709` (`profile_path`)
- `phoenix-config/src/lib.rs:4121-4133` (`phoenix_home_dir`), also `:1719-1720` (`discover_path`)

Chain: `PHOENIX_HOME → APPDATA/phoenix → XDG_CONFIG_HOME/phoenix → HOME/.config/phoenix`. Reimplemented in:
- `phoenix-security/src/secret.rs:181-199` (`auth_store_path`)
- `phoenix-security/src/execpolicy/layers.rs:24-38`
- `phoenix-agent/src/context_files.rs:255-267`
- `phoenix-skills/src/lib.rs:430-447`
- `phoenix-recipes/src/loader.rs:81-97`
- `phoenix-supervisor/src/state.rs:56-73`, `service.rs:356,378`
- `phoenix-api/src/lib.rs:1212`; `phoenix-plugins/src/host.rs:1246-1249`; `phoenix-memory/src/brain/mod.rs:128`; `phoenix-sandbox/src/state.rs:10`

### 4b. Secret / password reference resolution (`env:`, `file:`, `${VAR}`) — 5 implementations

- `phoenix-security/src/secret.rs:12-31` (`expand_env_placeholders`) + `:50-85` (`Secret::resolve`)
- `phoenix-storage-surrealdb/src/config.rs:188-220` (`resolve_reference`) — near-verbatim copy
- `phoenix-cli/src/server/store.rs:172-185` (`password_source`)
- `phoenix-config/src/lib.rs:3387-3396`
- `phoenix-credentials/src/lib.rs:311` (`CredentialRef::parse`)

### 4c. URL normalization — 3 helpers

- `phoenix-web/src/search/mod.rs:493-515` (full parse, strip fragment/slash, lowercase host, strip `www.`)
- `phoenix-web/src/crawl.rs:289-300` (parse, strip fragment/slash, keep scheme)
- brain-agent `tools/web_search.rs:270-272` (`trim_end_matches('/').to_lowercase()` — crude)

### 4d. SSRF / private-IP checks — 4 implementations

- `phoenix-security/src/ssrf.rs:124-150` (`is_blocked_ip`, loopback/private/link-local/CGNAT/metadata/IPv6 ULA)
- brain-agent `tools/ssrf.rs:7-59` — near-identical with reason strings
- `phoenix-web/src/url_policy.rs:1-7,37-93` (`host_is_private`, `METADATA_HOSTS`)
- `phoenix-web/src/web_extract.rs:68-75` (manual string-prefix checks)

### 4e. Redaction — 3 independent secret-pattern catalogs

- `phoenix-core/src/redact.rs:21-32`
- `phoenix-security/src/redact.rs:1-60` (10 regexes + `register_secret`)
- `phoenix-sanitization/src/redact.rs:1-20,28+` (`SENSITIVE_KEY_HINTS`, `SECRET_TOKEN_PREFIXES`)
- brain-agent `shim/utils/sanitize.rs:11-33,265-303` (763 lines)
- `phoenix-notify/src/redact.rs` is a thin intentional re-export; `phoenix-events/src/streams.rs:138-152` separate.

### 4f. Exponential backoff with jitter — ~7 implementations

`phoenix-utils/async_utils/backoff.rs:5-13` (jitter 0.9–1.1); `phoenix-models/retry.rs:50-64` (half-interval); `phoenix-provider-types/retry.rs:64-80` (0.8–1.2); `phoenix-supervisor/backoff.rs:1-95` (full struct); `phoenix-storage-surrealdb/connection/mod.rs:756-758`; `phoenix-web/http.rs:466`; brain-agent `shim/utils/retry.rs:23-34`. Jitter formulas differ.

### 4g. Text truncation — 9+ variants

`phoenix-tui/usage_overlay/mod.rs:848`, `terminal_tool_display/mod.rs:147`, `render/swarm_tiles.rs:241`, `swarm_gallery.rs:1704`, `render/mod.rs:71,112,162`, `memory_tiles.rs:145`; `phoenix-swarm/swarms/agent.rs:816`; `phoenix-events/streams.rs:141-150`; `phoenix-plugins/declarative.rs:172-180`.

### 4h. `frontend_url()` — 2 implementations

`phoenix-cli/server/tray.rs:29-44` (validates with `Url::parse`, uses const) vs `phoenix-api/src/lib.rs:1195-1201` (simple fallback literal). Both read `PHOENIX_FRONTEND_URL`, fall back to `http://127.0.0.1:3000`.

### 4i. Block-level duplication (from prior `DUPLICATION_REMAINING_REPORT.md`)

- **Capability-ledger preamble** — 269 occurrences (268 byte-identical), 4 lines each, 27 files (~800 lines). Evidence: `parity/completion.rs:1352`, `parity/company_ops.rs:117`, `parity/arena_ext.rs:83`, `routes/company/enterprise_pipeline.rs:158,194,307,574,877`. A `require_ledger!` macro now exists but adoption is partial.
- **Raw `Utc::now().to_rfc3339()`** — 414 occurrences / 126 files; canonical `phoenix_utils::time::now_rfc3339` exists at `time.rs:6` but only 54 calls. 9 remaining local `now_rfc3339()` definitions: brain-agent `work_status.rs:492`, shim/store.rs:222; `phoenix-memory/lifecycle_jobs/mod.rs:225`, `cognition_engine/maintenance/profiles.rs:7`; `phoenix-swarm/types.rs:577`, `api/routes.rs:280`, `messaging/messages.rs:139`; `phoenix-lane/registry.rs:91`.
- **Streaming provider wrapper** — 9 copies × ~45 lines in `phoenix-agent-ai` (`azure_openai_responses.rs:248`, `anthropic/stream.rs:124`, `google_vertex.rs:139`, `google.rs:80`, `openai_responses.rs:103`, `bedrock/mod.rs:221`, `mistral/stream.rs:45`, `openai_codex_responses/mod.rs:104`, `openai_completions/stream.rs:463`) (~400 lines).
- **`copy_tree(src,dst)`** — 4 byte-identical × 18 lines at `phoenix-harness/proposer.rs:1082`, `selection.rs:697`, `substrate/codex.rs:682`, `substrate/opencode.rs:675`; canonical `fs_util.rs:9` now exists but `context.rs:442` keeps a divergent version.
- **Route-local `api_error`** — was 16 definitions; a shared `api_error_json` now exists at `routes/mod.rs:70` (trap: crate-level `api_error` emits `{"detail":...}`, locals emit `{"error":...}` — must stay two helpers).
- **Swarm `run()` wrapper** — ~25 sites / 15 files in `phoenix-swarm/src/swarms/structures/` (~200 lines).
- **`storage_error` 3-line inherent methods** — 13 definitions in `phoenix-storage-surrealdb/src/repositories/` (`agent_message_repository.rs:77`, `approval_repository.rs:23`, `audit_repository.rs:95`, `assistant_repository.rs:75`, `automation.rs:77`, `bot_repository.rs:99`, `conversation.rs:166`, `mcp_task_repository.rs:74`, `run_repository.rs:29`, `scorecard_repository.rs:66`, `session_search.rs:46`, `tool_ledger.rs:25`, `usage_repository.rs:26`).
- **`key()` record-id wrappers** — 16 remaining in the same repositories (most now delegate to `common::record_key_from_*`).

---

## 5. Backend — Duplicate Types / Structs

Automated scan found **87 public type names declared in >2 files**:

| Type | Declarations |
|---|---|
| `Config` | `phoenix-config/lib.rs:69`; brain-agent `shim/config/types.rs:17`; `graph-engine/codegraph/mod.rs:761`; agent-types |
| `ProviderConfig` | `phoenix-config/lib.rs:4550`; brain-agent `shim/config/types.rs:1954` |
| `ModelConfig` | `phoenix-config/lib.rs:4613`; `provider-types/model.rs:35`; `phoenix-api/routes/company/workforce.rs:271` |
| `AgentConfig` | `phoenix-config/lib.rs:5055`; brain-agent `shim/config/types.rs:970`; `durable-core/doc.rs:47`; `swarm/swarms/agent_loader.rs:9` |
| `MemoryConfig` | `phoenix-config/lib.rs:5424`; brain-agent `shim/config/types.rs:1302`; `phoenix-memory/lib.rs:135` |
| `AuditEvent`/`AuditEntry` | `phoenix-core/audit.rs:106`; `company-workspace/lib.rs:2825` |
| `Permission`/`Role` | `phoenix-security/identity/permission.rs:172`; `phoenix-security/policy.rs:23`; `storage-surrealdb/contracts/company_os.rs:185`; `workflow/lib.rs:277`; `swarm/types.rs:396` |

Largest parallel schema: `phoenix-config/lib.rs` `Config` vs brain-agent `shim/config/types.rs:17-71` `Config` — 1,930 trimmed matching lines (24.4% of the config file). **Verdict: intentional legacy shim, not literal copy-paste.**

---

## 6. Config File Duplication & Conflicts

### 6a. `phoenix.toml` ⇄ `phoenix.toml.example`

- 1,150 vs 1,136 lines; git diff 277 insertions / 291 deletions; **882 identical lines (~77%)**.
- Conflicting settings (active → example):

| Setting | `phoenix.toml` | `phoenix.toml.example` |
|---|---|---|
| `default_model` | `"nemotron"` (:3) | `"default-chat"` (:1) |
| inline `[[providers]]`/`[[models]]` | present (:12-117), 6 models | absent (says providers live in llm.yaml) |
| `cors_origins` | `["http://127.0.0.1:3000",...]` (:125) | absent |
| `embedding_provider/model/vector_dim` | `ollama`/`all-minilm`/`384` (:228-230) | commented `openai`/`text-embedding-3-small` |
| `consolidation_enabled` | `true` (:255) | `false` (:125) |
| `enable_subagents` | `true` (:431) | `false` (:367) |
| `guardian` | `true` (:447) | `false` |
| `workspace_roots` | `["agent-workspace"]` (:519) | `["."]` (:505) |
| `max_auto_risk` | `"mutating"` (:527) | `"read_only"`/commented |
| `allow_shell` / `process_sandbox` | `true` / `"trusted_local"` (:531,534) | `false` / `"disabled"` (:517,520) |
| `code_mode mode` | `"bridge"` (:614) | `"off"` (:597) |
| `shell_allowlist` | 9 tools (:633) | `[]` (:613) |
| `browser` / `deep_research` | `true`/`true` (:757,772) | commented |
| `agent.max_steps` | `60` (:818) | `6` (:803) |
| `service.autostart` | `true` (:919) | `false` (:923) |

- `[evolution]` and `[harness]` blocks are identical in both.
- **Bug risk:** `crates/kernel/phoenix-config/src/lib.rs:7103-7110` test `shipped_example_config_parses_and_validates` uses `include_str!("../../../phoenix.toml.example")` — validates the *example*, never the active file.

### 6b. `llm.yaml` ⇄ `llm.example.yaml`

109 vs 246 lines, ~65% identical. Conflicts: `max_output_tokens` 1024 vs 4096; `max_total_tokens` 200000 vs 400000; `max_cost_usd` 1.00 vs 2.00; `max_steps` 40 vs 60; `max_tool_calls` 80 vs 120; `max_wall_clock_secs` 600 vs 900; providers only `openrouter` vs 6; models `chat` vs `chat/fast/vision`; profiles 3 vs 5. **Mitigating:** `[llm] enabled = false` in `phoenix.toml:6` and `.phoenix-agent-run.toml:4` so `llm.yaml` is dormant. `phoenix.toml:11-12` explicitly says the loader "does not hydrate the providers in this workspace's `llm.yaml` profile correctly" — the duplication exists *because* of a known loader bug.

### 6c. `config/evolution/defaults.toml` ⇄ `phoenix.toml [evolution]` ⇄ Rust `Default` — 3 copies, 11 stale

| Setting | defaults.toml | phoenix.toml | Rust `lib.rs` |
|---|---|---|---|
| `iterations` | **3** (:8) | 10 (:973) | 10 (:1124) |
| `population_size` | **4** (:10) | 5 (:974) | 5 (:1127) |
| `max_tool_desc_size` | **2000** (:23) | 500 (:985) | 500 (:1133) |
| `train_ratio` | **0.6** (:31) | 0.5 (:994) | 0.5 (:1142) |
| `val_ratio` | **0.2** (:33) | 0.25 (:995) | 0.25 (:1145) |
| `holdout_ratio` | **0.2** (:35) | 0.25 (:996) | 0.25 (:1148) |
| `min_improvement` | **0.01** (:38) | 0.0 (:1001) | 0.0 (:1181) |
| `max_regression` | **0.0** (:40) | 0.02 (:1002) | 0.02 (:1151) |
| `confidence_threshold` | **2.0** (:43) | 0.0 (:1004) | 0.0 (:1183) |
| `iteration_timeout_secs` | **90** (:46) | 300 (:1007) | 300 (:1154) |
| `run_timeout_secs` | **900** (:48) | 3600 (:1008) | 3600 (:1157) |
| `automatic_promotion` vs `require_approval` | `false` (:61) | `true` (:1017) | `true` (:1190) — inverted key names |
| `max_tokens`/`max_cost_micros` (commented) | 80000/5000000 (:54,56) | 200000/2000000 (:1011) | `None`/`None` (:1188) |

Identical ones: `max_skill_size` 15000, `max_growth` 0.2, `eval_dataset_size` 20, `max_retries` 2, `max_concurrent_jobs` 1. The file header says it is documentation, not loaded — but it is the copy someone will follow.

### 6d. Other config copies

- `.phoenix-agent-run.toml` — fourth minimal config: its `nemotron` → `nvidia/nemotron-3-ultra-550b-a55b:free`, `max_output_tokens=128` (:30-34) conflicts with `phoenix.toml`'s `nemotron-3.5-lightning:free`, `4096` (:73-79).
- `deploy/phoenix.production.toml` vs `phoenix.toml.example` — auth enabled `true` vs `false`, workspace roots `["workspace"]` vs `["."]`, read_only `true` vs absent, provider `openai`/`https://api.openai.com`/`env:PHOENIX_API_KEY`/`gpt-4.1-mini` vs `openai-compatible`/`.../v1`/`env:OPENAI_API_KEY`/`gpt-4o-mini`.
- `llm.schema.json` duplicates its own property list (top-level `properties` :8-56 vs `definitions.layer.properties` :58-80).
- `retry_base_delay_ms` 500 (`llm.yaml:27`) vs Rust `default_retry_base_delay_ms()` = **250** (`lib.rs:6219`); `retry_max_delay_ms` 8000 vs Rust **30_000** (`:6222`).

---

## 7. Seed Data Duplication

`seed/README.md:1-9` claims the folder is the "only place starter data lives" — but payloads exist in **two formats**, and `seed/import.ps1:44` imports **only `*.surql`**.

### 7a. `008_config.surql` ⇄ JSON/MD templates (exact mirrors)

| Surql line | Duplicate source | Content |
|---|---|---|
| :2 `kv:seed_blueprints` | `seed/templates/blueprints.json` (106 ln) **and** `blueprints.rs` (Rust) | 4 blueprints — **3 copies** |
| :3 `kv:seed_archetypes` | `seed/templates/company-archetypes.json` | 4 archetypes |
| :4 `kv:seed_archetypes_core` | `seed/templates/company-archetypes-core.json` | 5 archetypes |
| :5 `kv:seed_free_models` | `seed/catalogs/free-models.json` (12 ln) | **byte-for-byte same JSON array**, minified |
| :6 `kv:seed_project_templates` | `seed/templates/project-templates.json` (42 ln) | 5 templates |
| :7 `kv:seed_compaction` | `seed/prompt-templates/context/compaction.md` (40 ln) | same prompt |
| :8 `kv:seed_compaction_summary` | `seed/prompt-templates/context/compaction_summary.md` (65 ln) | same template |

### 7b. Other seed mirrors

- `002_prompt_templates.surql:2-5` ⇄ `seed/prompt-templates/collaboration/{plan.md,default.md}` and context compaction files. **Compaction prompt is stored twice in the DB** (`002:4-5` as `prompt_template` and `008:7-8` as `kv:`).
- `001_skills.surql:2-17` — 16 `skill_doc` records whose `body_md` is the full text of `seed/skills/{coding,commit,...,tech-debt-tracker}/SKILL.md` (verified identical for `security-review` and `tech-debt-tracker`).
- `003_souls.surql:2-3` bodies identical to `seed/brain-templates/runtime/SOUL.md:1-5` and `USER.md:1-3`.
- `brain-templates/shim/` vs `brain-templates/runtime/` — 9 same-named files (`AGENTS.md`, `BOOT.md`, `CODE.md`, `HEARTBEAT.md`, `MEMORY.md`, `SECURITY.md`, `SOUL.md`, `TOOLS.md`, `USER.md`) with divergent content; shim compiled via `include_str!` in brain-agent, runtime has no consumer.
- Frontend empty fallbacks vs seeded catalogs: `frontend/src/lib/api.ts:556` `BUILTIN_FREE_MODELS: AIModel[] = []` and `lib/projects.ts:674` `PROJECT_TEMPLATES: ProjectTemplate[] = []` despite full catalogs in seed.

---

## 8. Database Schema Duplication

### 8a. Where the schemas live

- SurrealDB DDL: `crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs` — **4,400+ lines, 264 `DEFINE TABLE IF NOT EXISTS`**, plus `schema/execution_schema.rs` (6 tables).
- SQLite schema is **not vendored** — it lives in an external `phoenix_storage` crate (referenced by `tests/crates/phoenix-storage-surrealdb/migration.rs:87-88`, expects ≥170 tables at :103). `crates/compat/storage/` is empty.
- Only `.surql` files are the 8 seed files; no `.sql` migrations in the repo.

### 8b. SQLite test schema ⇄ SurrealDB schema (two DDL dialects for same entities)

| SQLite fixture (`migration.rs`) | SurrealDB (`schema/mod.rs`) |
|---|---|
| `threads` :563,597,653,758,1015 | `thread` :1134, `thread_state` :1155, `thread_history` :1165, `thread_branch` :1177 |
| `context_windows` :599, `context_window_messages` :601 | `context_window` :1506, `context_window_message` :1527 |
| `runs` :657,762,1019,1099 | `run` :1545, `run_event` :1576 |
| `goals` :709,822,908 | `goal` :1593, `goal_contract` :1610, `goal_assessment` :1625 |
| `tasks` :827, `task_deps` :839 | `task` :1670, `task_dep` :1818 |
| `bots`/`swarms`/`swarm_members` :913,924,931 | `bot` :1846, `swarm` :2002, `swarm_member` :2046 |
| `approvals` :1023,1103 | `approval` :2097 |
| `users`/`sessions`/`personal_access_tokens` :167,173,178 | `auth_user` :1418, `auth_session` :1436, `personal_access_token` :1453 |
| `automations`/`automation_runs`/`automation_receipts` :265,274,280 | `automation` :1274, `automation_run` :1305, `automation_receipt` :1323 |
| memory families :32,352,358,438-463,1177-1198,1325,1329,1393 | `memory_*` :187,245,260,293,307,319,445,483,506,527,542,565,583,605,626 |

### 8c. Duplication inside the SurrealDB DDL

- `phoenix_project*` tables defined **twice**: `SCHEMAFULL` at `mod.rs:2254-2424` and again as `SCHEMALESS` at `mod.rs:3186-3199` (same names with `phoenix_` prefix).
- Index `session_peer_name` defined at `mod.rs:93` (`COLUMNS name UNIQUE`) then **overwritten** at `:116` with different columns (`owner_id, name UNIQUE`).
- Table-name constants (`mod.rs:5-61`) duplicate the literal names in DDL strings (`mod.rs:77+`) — two sources of truth for every table name.
- Three separate `SCHEMA` constants: `storage-surrealdb/schema/mod.rs:65`, `phoenix-memory/letta/schema.rs:18`, brain-agent `shim/db/schema.rs:1`; plus `SCHEMA_STATEMENTS` at `attachment_store/surreal_store.rs:17`, `graph-engine/agent_graph_store/surreal_store.rs:20`, `phoenix-rig-agent/session_log.rs:6`.
- Seed records restate schema field contracts (e.g. `006_kanban_cards.surql:2-5` fields must exist in `mod.rs:1670-1723`).

---

## 9. Model / Catalog Data Duplication

### 9a. Mutually exclusive catalogs

| File | Active? | Catalog |
|---|---|---|
| `phoenix.toml:12-117` | **YES** (llm flag off) | `qwen3.8-27b`, `gpt-oss-120b`, `llama3.3-70b`, `nemotron`, `nemotron-ultra`, `north-mini-code`; default `nemotron` |
| `llm.yaml:57-109` | NO | `chat` = `openai/gpt-4o-mini`, price 0.15/0.60; `fast`/`vision` |
| `llm.example.yaml:93-244` | template | `chat/fast/vision` = gpt-4o-mini; `local` = `ollama:llama3.2`; `hybrid` = `gpt-4.1-mini` |
| `.phoenix-agent-run.toml:30-34` | separate | `nemotron` → `nemotron-3-ultra-550b-a55b:free`, out 128 (conflicts with phoenix.toml out 4096) |
| `deploy/phoenix.production.toml:42-54` | container | `openai` → `gpt-4.1-mini`, ctx 32768, out 1024 |
| `seed/catalogs/free-models.json:2-11` + `seed/008_config.surql:5` | DB seed | 10 `alpha-free` / `free:*` ids |
| `crates/kernel/phoenix-config/catalog/model_catalog.yaml` | compiled (`lib.rs:66` `BUILTIN_MODEL_CATALOG`) | different `free:*` set (adds `gpt-oss-20b`, `gemma4:31b`; different display names) |
| `frontend/src/lib/model-menu.ts:65,71,76` | UI | no catalog, 5 copies of "is free" heuristic |

Flipping `[llm] enabled = true` swaps from the free OVH/Nemotron catalog to **paid** `gpt-4o-mini` with a $1 budget. Nothing reconciles the catalogs.

### 9b. Declarative provider catalogs (51 JSON files)

`crates/plugins/models/phoenix-models/src/providers/declarative/definitions/*.json`:
- **56 model names declared in >1 file** (aggregator routers): `deepseek-v4-pro` in 7 files; `glm-5.1` in 6; `glm-5.3`/`minimax-m2.7` in 5; `openai/gpt-oss-120b` in `groq.json`, `ionet.json`, `scaleway.json`, `tanzu.json`, `together.json` with identical `{context_limit:131072, max_tokens:8192}` blocks.
- No base_url values duplicated across files; no pricing fields. Overlap intentional but per-model limits are copy-pasted.
- Other compiled catalogs: `canonical_models.json` (~200k lines), `canonical_mapping_report.json`, `provider_metadata.json`, `model_catalog.yaml`.

---

## 10. Frontend — Enum / Catalog Mirrors

### 10a. 42 view IDs in 5 places

| File : lines | Form |
|---|---|
| `NavTabs.tsx:58-128` | hand-written `WorkspaceView` type union |
| `NavTabs.tsx:141-192` | `WORKSPACE_TABS` array (42 rows of id/label/icon/blurb/category) |
| `lib/workspace-view.ts:1-92` | `WORKSPACE_VIEW_IDS` array (same 42 strings); `:94` re-derives the type |
| `ChatView.tsx:184-405+` | ~40 repeated `dynamic(() => import(...))` blocks |
| `ChatView.tsx:3911-4180` | render ternary chain repeating every id |
| `OverviewSection.tsx:50-82` | `CARDS` array (31 rows re-listing ids/labels/blurbs) |

Documented as a "four-place wiring rule" at `NavTabs.tsx:48-57`; pinned by `frontend/tests/unit/workspace-nav.test.mjs`. Comments at `workspace-view.ts:13-16` and `:44-49` record historical bugs when `"run-inspector"` and `"reliability"` were missing from the array.

### 10b. Effort levels — 7 TS values vs 5 Rust variants

- `lib/api.ts:598` `FALLBACK_EFFORT_LEVELS` = `["none","minimal","low","medium","high","xhigh","max"]`
- `lib/reasoning-effort.ts:31` `FALLBACK_LADDER` = identical 7 values; `:34-42` `FALLBACK_LABELS`
- `api.ts:649,652` return `reasoningEffortLabels: {}` on failure (diverged from the labels table)
- Backend: `crates/contracts/phoenix-provider-types/src/thinking.rs:301-307` `ThinkingEffort` = 5 variants (`Off/Low/Medium/High/Max`); `:313-317` aliases `off|disabled|none`, `medium|med`, `max|xhigh`. Frontend aliases at `reasoning-effort.ts:82-98`.

### 10c. Kanban — 3 TS + 3 Rust vocabularies (real mismatches)

| File : lines | Values |
|---|---|
| `lib/kanban.ts:33-40` | `SERVER_KANBAN_STATUSES` = backlog, todo, in_progress, review, done, blocked |
| `lib/kanban.ts:54-61` | `KANBAN_COLUMNS` = todo, in_progress, review, done |
| `lib/kanban-board.ts:11-20` | `CardStatus` = backlog, todo, ready, in_progress, blocked, review, testing, approval, done |
| `lib/kanban-board.ts:23` | `SYNCABLE_STAGES` = exact duplicate of `KANBAN_COLUMNS` ids |
| `lib/kanban-board.ts:25-34` | `COLUMNS` = 8 columns, verbatim duplicate hints from `kanban.ts:58-60` |
| `lib/kanban-board.ts:367` | fourth spelling `"backlog todo in_progress in_review done blocked"` (`in_review` vs `review`) |
| Rust `parity/company_ops.rs:31`, `office.rs:34` (+ mirrors) | `COLUMNS = ["backlog","in_progress","review","done"]` |
| Rust `phoenix-kanban/domain/card.rs:58-70` | 14-way `CardStatus::parse` vocabulary |
| Rust `phoenix-kanban/lib.rs:94` | JSON enum with 7 values |

**Mismatch:** frontend `SYNCABLE_STAGES` uses `todo` where Rust `COLUMNS` uses `backlog`; `review` vs `in_review`.

### 10d. Tool-name / status vocabularies

- `lib/agent-ui.ts:51-163` — 12 name arrays (`TERMINAL_NAMES` 14, `FILE_WRITE_NAMES` 8, `SEARCH_NAMES` 19, etc.) mirroring `alpha.tools.builtins`; `:173-203` `classifyTool()` precedence table.
- `agent-ui.ts:314` `EXIT_MARKER` regex is byte-identical to `runs-inspector.ts:678` `SHELL_EXIT_MARKER` (comment at :308-312 says they must agree).
- `lib/completion.ts:46-144` — 9 status/state catalogs + 30 `EVENT_KINDS`; `lib/side-effects.ts:40-46`; `lib/sentinel.ts:67,440-472` (one 5-value verdict vocabulary in 3 switches within the same file); `lib/mods.ts:64,67`; `lib/group-coordination-model.ts:289,291`. Values `blocked`, `failed`, `passed`, `pending` recur across 4–5 files.

### 10e. Provider catalogs and the "is free" predicate

- `lib/model-menu.ts:119-132` `QUICK_KEY_PROVIDERS` — 12 providers with tier labels.
- `SettingsSection.tsx:77-85` documents deliberate removal of the hardcoded provider catalog (it had drifted: `union-alpha` thinking support disagreed with backend).
- **Diverged predicate, 3 copies:** `model-menu.ts:65-76` (most complete), `SettingsSection.tsx:1157-1169` (no explicit prefix list), `api.ts:607` (shortest). Plus `model-capabilities.ts:338`.

---

## 11. Frontend — Constants, Types, Utilities, Routes, UI Text

### 11a. Port/URL constants

| Value | Occurrences |
|---|---|
| **8181** | `lib/phoenix/config.ts:11`; `vite.config.ts:20`; `src-tauri/src/lib.rs:27-28,60,401,525`; `tauri.conf.json:7,19`; `apps/desktop/src/PhoenixApp.cs:19,234`; `launch-phoenix.ps1:5,55`; `apps/downloader/src/main.rs:98,114` — **8 files** |
| **3000** | `vite.config.ts:41`; `PhoenixApp.cs:20,234`; `launch-phoenix.ps1:110-111` |
| **11434** | `SettingsSection.tsx:140,950,1017,1046`; `WorkforceSection.tsx:468` |
| **1234** / **8000** | `SettingsSection.tsx:962,969` / `:974,980` |
| **192.168.1.20:8001** | verbatim hint in `PeerConnectPanel.tsx:443` and `PeerNetworkSection.tsx:421` |
| **`CREATE_NO_WINDOW = 0x08000000`** | `src-tauri/src/lib.rs:38` and `apps/downloader/src/main.rs:9` |

### 11b. Duplicate types

- `WorkspaceView` — two definitions (§10a).
- `ChatMessage` — `types/chat.ts:108-127` vs `lib/workspace-api.ts:86-92` (different shapes, same name).
- Kanban card — `workspace-api.ts:56-67` vs `kanban.ts:84+` vs `kanban-board.ts:43+` (three shapes).
- Tool call — `types/chat.ts:30` vs `runs-inspector.ts:688,730`.
- `PeerConversationMode` type (`lib/peer-network.ts:6-11`) + `MODES` array (`PeerNetworkSection.tsx:49-54`) + prose (:462).

### 11c. Duplicate utilities

- **URL normalizers**: `api-client.ts:1-16` `normalizeGatewayBase`, `phoenix/config.ts:26-36` `phoenixBaseUrl`, `api-client.ts:64-69` `apiUrl`, `phoenix/client.ts:23` sentinel origin `"http://phoenix-relay.local/api"`.
- **Envelope unwrapping**: canonical `api-envelope.ts:13,48,69,80` (header admits *"Every feature client used to re-implement `asList`"*) yet local copies remain in `http.ts:75,86`, `proactive.ts:177`, `external-alpha.ts:179`, `peer-network.ts:140`, `sse-reducer.ts:243`, `bot-subagent-preset.ts:24`, `phoenix/transform.ts:25,42`, `completion.ts:520`, `mods.ts:291`.
- **Coercion helpers ~30 copies**: `optNum` in `apex.ts:37`, `completion.ts:524`, `side-effects.ts:155`, `integration.ts:125`, `mods.ts:249`, `intelligence.ts:171`, `harness-lab.ts:554`, `systemMonitor.ts:162`; `optStr` in 6 of those; `optBool` in 5; `strOrNull` in 5; `countMap`/`optCounts` byte-identical in `side-effects.ts:175-184` and `mods.ts:280-289`.
- **Truncation**: `sse-reducer.ts:299-301` vs ad-hoc `slice(0,8000)` in `SubagentsSection.tsx:165`, `SystemSection.tsx:120`.
- **`formatDuration`** 3 different implementations: `activity.ts:141-148`, `network-wait-view.ts:72-83`, `war-room-model.ts:277-283`.
- **`clamp`**: `phoenix/rules.ts:537`, `workspace-menu-geometry.ts:66`, `mods.ts:483` + clamp families in 5 more files.

### 11d. Route / mapping tables

- `lib/phoenix/rules.ts:134-261` `RULES` is the consolidated UI→API path table (single source, intentional).
- `lib/auth-session.ts:30,35,47,48,59,61` hardcodes six full `/api/v1/auth/*` paths bypassing `RULES` — and `/api/v1/auth/me` appears **twice in the same file** (:30 and :61); `operator.ts:18` comments a third spelling `GET /api/auth/me`.
- `src-tauri/src/lib.rs:60` embeds raw HTTP literal `b"GET /api/ready HTTP/1.1\r\nHost: 127.0.0.1:8181..."`.

### 11e. UI text duplication

- `"What needs doing?"` at `CompanySection.tsx:916`, `KanbanSection.tsx:1442,2030`, `BotOpsSection.tsx:240`.
- **Whole card-edit form duplicated in one file**: `KanbanSection.tsx:1434-1457` vs `:2026-2042`; four placeholders repeated at `:1760/1804/1819/1832` vs `:2146/2166/2177/2186`.
- `"Search conversations..."` at `ThreadSidebar.tsx:538` and `:636` (same file).
- **Nav ↔ Overview blurbs**: 11 exact repeats between `NavTabs.tsx:141-192` and `OverviewSection.tsx:50-82` (e.g. `"Custom personas"` :169↔:54, `"What the agent remembers"` :168↔:67).
- Branding `"Phoenix"` distributed across `branding.ts`, `manifest.webmanifest:2-3`, `tauri.conf.json:3,14`, `PhoenixApp.cs:15`, `src-tauri/lib.rs:525`, `generate-sitemap.ts`, `ai.txt`, `security.txt`.

---

## 12. Cross-Layer Duplication (Frontend ↔ Backend)

| Frontend hardcode | Backend mirror |
|---|---|
| Effort ladder (7 values) `reasoning-effort.ts:31`, `api.ts:598` | `thinking.rs:301-317` `ThinkingEffort` (5 variants + aliases) |
| Kanban `SYNCABLE_STAGES`/`KANBAN_COLUMNS` | `parity/company_ops.rs:31`, `office.rs:34` `COLUMNS` (identical to each other, uses `backlog`); `office.rs:326,399` `in_review↔review` |
| `CardStatus` 8 stages `kanban-board.ts:11-34` | `phoenix-kanban/domain/card.rs:58-70` + `lib.rs:94` |
| Tool-name families `agent-ui.ts:51-163` | `alpha.tools.builtins` (client-only mirror; source absent) |
| Exit-marker regexes `agent-ui.ts:314`, `runs-inspector.ts:678` | sandbox exit-marker grammar (comment cites `sandbox/tools.py::_BASH_EXIT_MARKER_TAIL_RE`) |
| Port 8181 in 8 files | `src-tauri/lib.rs:401` writes `[server]\nport = 8181` into generated config |
| `CREATE_NO_WINDOW` | `src-tauri/lib.rs:38` + `downloader/main.rs:9` |
| `"Phoenix"` product name | Tauri config, C# launcher, manifests, sitemap |

---

## 13. Deploy / Scripts / CI Duplication

### 13a. Dockerfiles

- `deploy/Dockerfile` and `deploy/Dockerfile.production` are **byte-identical** (MD5 `74407D9E03C8B79574EB5749E00694E2`, 43 lines, zero diff). Both hardcode `NODE_VERSION=24.21.0` (:3), `RUST_VERSION=1.99.1` (:4), `pnpm@11.25.0` (:8), `EXPOSE 8181` (:42). `docker-compose.yml:10` references `.production`; `Dockerfile` is dead weight.
- `frontend/Dockerfile:4,6` independently hardcodes `node:24.21.0-alpine` and `pnpm@11.25.0`.
- `deploy/docker-compose.yml:21-25` has malformed YAML (`logging:` indented 4 spaces, `options:z` stray char) — a corrupted duplicate of a standard block.

### 13b. Install/setup scripts (same logic, two languages)

- `install.ps1` (65 ln) ⇄ `install.sh` (55 ln): GitHub repo `itsPremkumar/phoenix`, release API, config-copy triple (`phoenix.toml.example→phoenix.toml`, `llm.example.yaml→llm.yaml`, `.env.example→.env`) at :51 / :40, `phoenix service install` at :61/:51, 30-iteration health loop at :63-73/:53-64. Conflict: `.cmd` hint refers to nonexistent file (only `setup.ps1` exists).
- `setup.ps1` (620 ln) ⇄ `setup.sh` (83 ln): config copies, prerequisite checks, frontend build, cargo install, doctor, 30× health loop. Conflict: `setup.sh:2` claims standalone SurrealDB but does nothing for it; `setup.ps1` handles it extensively (:275-374,438-525).
- Repeated patterns: WMI-detached launch verbatim in `start.ps1:83-84` and `dev-backend.ps1:148-149`; space-free build-dir story 3× (`setup.ps1:18-27,219-241`, `start.ps1:13-16,55-56`, `dev-backend.ps1:70-80`); sccache neutralization 2×.

### 13c. Version numbers repeated

| Version | Copies |
|---|---|
| SurrealDB `4.0.1` | `Cargo.toml:274`; Cargo.lock (25+); `surreal_sidecar.rs:8`; `install-surrealdb.ps1:6`; `setup.ps1:10,60,279`; brain-agent Cargo.toml:117; arch-test baseline |
| Node `24.21.0` | `deploy/Dockerfile:3`, `Dockerfile.production:3`, `frontend/Dockerfile:4`, production-verification.yml:34,86 — **5** |
| Rust `1.99.1` | both Dockerfiles:4, workflow :18,40,91 — **5** |
| pnpm `11.25.0` | both Dockerfiles:8, `frontend/Dockerfile:6`, `frontend/package.json:6,9`, release.yml:38,86, `production-build.test.mjs:27` — **8** |

---

## 14. Test Fixture Duplication

- The entire `phoenix-api-parity` route suite duplicates all `#[cfg(test)]` modules of the 32 mirrored files (§2a).
- `"correct horse battery staple"` password — 36 occurrences across ~18 files under `tests/crates/phoenix-api/` (`agent_memory.rs:61,77`, `audit.rs:39,55`, `automations.rs:37,53`, `captures.rs:37,53`, `context_windows.rs:37,53`, `evolution.rs:171,187`, `groups.rs:39,55`, `identity.rs:19`, `memory.rs:37,53`, `operations.rs:36,52`, `sessions.rs:38,54,370,385`, `skills.rs:36,52`, `surreal_assistants.rs:29,79,99`, `threads.rs:36,52`, `workflows_and_projects.rs:38,54`, `tool_permissions.rs:36,52`, `workforce.rs:36,52`).
- `"test-token"`, `"sk-test"`, `"test-secret"`, `"hunter2"` similarly repeated across config/security/models tests.
- `write_json` ×38, `bind` ×20, setter helpers ×8 — identical test helpers (documented in `DUPLICATE_FEATURES_REPORT.md`).
- Four 0-byte placeholder files: `phoenix-agent-types/src/ai/tests.rs`, `incident/classify_tests.rs`, `storage-surrealdb/src/records/browser_runs.rs`, `phoenix-python/src/lib.rs`.

---

## 15. Prior Audits Already in the Repo

The project already contains six prior duplication reports — this document consolidates and updates them:

| Doc | Key content |
|---|---|
| `docs/DUPLICATE_FEATURES_REPORT.md` | 2,798 files → 43,441 functions hashed. Zero identical-logic-different-name groups; 6 families deliberately different (slugify ×8, duration formatters ×7, strip_ansi ×2, coerce_to_schema ×2, safe_record_id ×2, home-dir ×2); P5 constants 35 groups of same value / different semantics |
| `docs/CODEBASE_DEDUP_PROGRAM.md` | W1 storage-surrealdb (13 `key()` copies, `RecallWeights` ×2), W2 agent-ai oauth (7 identical helpers), W3 timestamps (158 files/36 crates), W4 terminal-ui (88 groups), W6 short-id (8 crates). Execution status table with commits |
| `docs/DUPLICATION_REMAINING_REPORT.md` | 8 ranked remaining items (~1,900 lines): ledger preamble 269 sites, raw timestamps 414 sites, streaming wrapper 9×, copy_tree 4×, api_error 16 defs, swarm run() 25 sites, storage_error 19, permission forwarders 4 |
| `docs/DUPLICATION_MERGE_PLAN.md` | Phase 1/2/3 merge plan with per-commit gates and "never merge" list |
| `docs/FEATURE_MERGE_PLAN.md` | F1 slug ✅, F2 duration ✅, F3 ANSI deferred, F4 safe_record_id ✅, F5 home-dir deferred, F6 test fixtures deferred; non-mergeables |
| `docs/CRATE_GROUP_REVIEW.md` | 11 confusing crate groups; F8 spill ✅, F9 subagent-control ✅; 9 orphan/staged crates inventory |
| `docs/SESSION_LEDGER_2026-11-17.md` §4 | "zero duplicate features remain (proven 5 ways)" — but block-level duplication remained |

**Important nuance:** the prior audits proved *whole-function feature duplication* was eliminated, but they **did not cover** the 33k-line parity mirror, config-file value drift, seed payload mirrors, cross-layer frontend↔backend vocabularies, or deploy/script duplication — all documented here.

---

## 16. Risk-Ranked Consolidation Roadmap

### P0 — Critical / easy wins
1. **Delete the 5 orphan files** in `phoenix-api/src` (`auth.rs`, `background_jobs.rs`, `http_security.rs`, `ownership.rs`, `workflow_executor.rs`) — kernel versions are live; ~1,585 lines of dead copies.
2. **Add a CI diff-gate for the parity mirror** — generate `phoenix-api-parity` routes from `phoenix-api/src/routes/parity/` instead of hand-copying 33,121 lines (or at minimum assert line-level identity in CI).
3. **Fix `config/evolution/defaults.toml`** to the actual values (iterations 10, population 5, tool-desc 500, ratios 0.5/0.25/0.25, improvement 0.0, regression 0.02, confidence 0.0, timeouts 300/3600) or generate it from Rust defaults.

### P1 — High risk of silent drift
4. **Pick one model catalog** — either fix the `llm.yaml` loader and delete inline `[[providers]]/[[models]]`, or delete/disable the dormant `llm.yaml`; align `llm.example.yaml`, `.phoenix-agent-run.toml`, `deploy/phoenix.production.toml`.
5. **Centralize shared helpers**: `phoenix_home_dir()` (12 sites), `Secret::resolve` (5 sites), `is_blocked_ip` (4 sites), redaction catalogs (3), backoff (7), `frontend_url()` (2).
6. **Hoist duplicated constants** to shared crates: Nostr relays, Ollama URL, `phoenix` ns/db, `root`, MDNS/DISCOVERY_PORT, port 8181, `CREATE_NO_WINDOW`, `MAX_RESPONSE_BYTES` (rename by semantics).
7. **Frontend**: generate the 42 view IDs from one source (derive tabs from `WORKSPACE_VIEW_IDS`); unify the 3 effort/6 kanban vocabularies with the Rust enums; consolidate `optNum`/`optStr`/`record`/`countMap` onto `api-envelope.ts`.

### P2 — Medium
8. **Generate the 8 `.surql` payloads** from `seed/*.json|md` (one source) — note only `.surql` is imported.
9. **Fix schema duplication**: remove the `phoenix_project_*` SCHEMALESS redefinitions, the `session_peer_name` index overwrite, and generate name constants from DDL.
10. **Adopt `now_rfc3339`** in the remaining 9 local definitions and 414 raw call sites; finish `require_ledger!` macro adoption (269 sites); finish `copy_tree`/`api_error_json` consolidation.
11. **Break the duplicated `KanbanSection.tsx` card form** into one shared component.

### P3 — Low / maintenance
12. **Delete `deploy/Dockerfile`** (keep `.production`); fix `docker-compose.yml:21-25` YAML; introduce a shared version manifest for 4.0.1 / 24.21.0 / 1.99.1 / 11.25.0.
13. **Migrate brain-agent `shim/config`** to `phoenix-config` types (1,930 parallel lines).
14. **Delete 0-byte placeholder test files**; add a shared test-fixture crate for the repeated credential literals.
15. **Update the stale `HARDCODE_AUDIT.md`** (this repo's earlier audit) — some paths it lists (e.g. literal `C:/Users/PREM KUMAR/...` at `phoenix.toml:201`) have since been replaced with `${APPDATA}` references.

---

*End of report. This document covers mirror crates, duplicate constants/functions/types, config conflicts, seed/schema/model catalog duplication, frontend catalog/utility/UI duplication, cross-layer contract drift, and deploy/script duplication across the entire Phoenix codebase.*
