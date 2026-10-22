# OpenCrabs → Phoenix Feature Parity & Porting Plan

> **Status:** IMPLEMENTED — Phases 0–7 landed; a few channel adapters and ops surfaces remain partial
> **Date:** 2026-10-22
> **Author:** Phoenix codebase audit + OpenCrabs upstream audit
> **Reference upstream:** [`opencrabs/opencrabs`](https://github.com/opencrabs/opencrabs) @ `main` (2,176 files, 2,125 under `src/`, ~983 stars, MIT, Rust 2024)
> **Target:** `phoenix` @ `41ffb58` → `0529351` (38 workspace members, ~129k LOC Rust, ~140 SQLite tables)
>
> **Implementation branch:** `feature/opencrabs-parity` — 12 commits, 104 files, +25,667 lines

---

## 0. Implementation status

| Phase | Status | What landed |
|---|---|---|
| **0 — Foundation** | **DONE** | `phoenix-cron`, `phoenix-brain` crates; `[scheduler]`, `[brain]`, `[commands]`, `[decisions]`, `[channels]`, `[providers.stt]`, `[providers.tts]`, `[browser]` config; 6 new `EventKind` variants; the migration set grew to `0033` |
| **1 — Autonomy foundation** | **DONE** | Cron parser (DST-correct, 5-field); cron store + scheduler loop + `cron_manage` tool + API + CLI; brain files with core/contextual split; `load_brain_file`; command catalog; lazy tool tiering + `tool_search` + name-only inventory |
| **2 — Self-heal & learning** | **DONE** | Self-heal detectors (phantom with 6 language packs, gaslighting, repetition, tool loop, XML tool-call recovery); decision cache with fingerprinting and shadow mode; epistemic belief store; feedback ledger with opportunity detection |
| **3 — Channels** | **DONE for the core** | Channel manager (allowlist, group filter, rate governor, durable bindings, transcript, idempotent outbox); **Telegram**, **Discord**, **Slack** and a **HMAC-signed generic webhook** adapter; the server poll loop; API + CLI. **Remaining:** WhatsApp, Trello, Signal, Google Chat |
| **4 — Multimodal** | **DONE** | `phoenix-voice` (STT/TTS with a fallback chain, four engines); `phoenix-browser` (the DevTools Protocol: navigate, content, click, type, find, screenshot, evaluate, wait); `phoenix-documents` (thirteen input formats, three output formats) |
| **5 — Memory & code intelligence** | **DONE** | Hybrid FTS5 + vector retrieval with RRF fusion; persisted embeddings; **chunked** retrieval as a third lane; daily logs as markdown files; `phoenix-codegraph` (tree-sitter symbols, call edges, imports) and the `code_graph` tool |
| **6 — Providers** | **DONE** | Prompt caching (Anthropic native, OpenAI-compatible); Gemini streaming; per-provider `context_window` / timeouts / `vision_model` / `generation_model`; the **CLI providers** (Claude Code, OpenCode, Codex) |
| **7 — Ops & UX** | **DONE for the core** | The usage dashboard with session categorisation and cache efficiency; `phoenix doctor --fix`; the **configuration watcher**; the approval-policy modes. **Remaining:** the onboarding wizard, the TUI parity work, `phoenix upgrade`, the service installer |

### New crates

| Crate | Purpose |
|---|---|
| `phoenix-cron` | Timezone-aware five-field cron parsing |
| `phoenix-brain` | The directive system: brain files, command catalog, file safety |
| `phoenix-decisions` | The exact-decision reuse ring |
| `phoenix-epistemic` | Belief tracking with confidence, decay and contradiction |
| `phoenix-channels` | The channel manager and the Telegram, Discord, Slack and webhook adapters |
| `phoenix-codegraph` | The parsed symbol and call-edge graph |
| `phoenix-documents` | Document parsing and generation |
| `phoenix-voice` | Speech to text and text to speech |
| `phoenix-browser` | Browser automation over the DevTools Protocol |

### Migrations

`0028_cron_jobs` · `0029_brain` · `0030_feedback_decisions_beliefs` · `0031_channels` · `0032_memory_search` · `0033_memory_chunks`

---

## 0.1 What was deliberately *not* ported

| OpenCrabs feature | Why |
|---|---|
| **Autonomous brain-file editing without approval** | Phoenix's approval-gated evolution with a holdout split is strictly safer and is a differentiator. The *signal* (the feedback ledger) was ported; the *autonomy* was not. |
| **The Telegram userbot (MTProto)** | Experimental, receive-only, and it runs with the operator's own session. It has no place in a runtime whose boundaries are auditable. |
| **`auto-always` as a default** | It exists (F-74) but is opt-in, bounded by `max_auto_risk`, and a `forbidden` execpolicy rule still wins. |
| **The theme packs and the mission-control panels** | Low value against the cost. The TUI keeps its three themes. |

---

## 1. Executive Summary

OpenCrabs is a **single-binary, self-improving, multi-channel autonomous agent** written in Rust. Phoenix is a **Rust-first, HTTP-native, governance-heavy agent platform** (server + web app + SQLite + RBAC + projects/groups/capability-mesh/evolution).

The two projects **share a language, a data store, and a large fraction of their vocabulary** (tools, memory, sub-agents, approvals, sandbox, streaming, budgets). They differ in *product surface*:

| | OpenCrabs | Phoenix |
|---|---|---|
| Primary surface | TUI + CLI + **Daemon + 6 messaging channels** | HTTP API + **web app** + TUI + CLI |
| Governance | Local files (`AGENTS.md`, safety gates) | **First-class**: RBAC, ownership, approvals, execpolicy, OS sandbox, side-effect journal, evolution promotion gate |
| Memory | 3-tier, hybrid FTS5+vector+RRF, epistemic beliefs | SQLite keyword + optional cosine rerank, 4 cognitive tiers, **staged proposals** |
| Self-improvement | **Autonomous** RSI edits brain files with no approval | **Approval-gated** `phoenix-evolution` with holdout promotion + rollback |
| Orchestration | Sub-agents, teams, cron, flows | Goals/tasks, swarms, **projects/groups/capability-mesh** |

### The headline finding

**OpenCrabs' 12 headline advantages over Phoenix are almost all *edge surfaces*, not core engine work.** Phoenix's core (agent loop, streaming, tool policy, sandbox, persistence, evolution) is **materially stronger** than OpenCrabs' core. What Phoenix lacks is:

1. **Any way to reach the user** outside the browser (channels: Telegram/Discord/Slack/WhatsApp/Signal/Google Chat/Trello) — *the single largest gap*
2. **No wall-clock scheduler** — cron rows are *stored* but no expression is ever parsed or fired
3. **No directive/brain-file system** — a single flat `config.system_prompt` string
4. **No voice, no browser automation, no document generation/parsing**
5. **No self-healing detectors** (phantom tool calls, gaslighting, XML tool-call recovery, rotation continuation)
6. **No hybrid memory retrieval** (FTS5 + vector + RRF), no vector index, no code graph
7. **No lazy tool tiering** — all ~21 tools are sent on every request
8. **`phoenix-a2a` is a 1-line stub**; `phoenix-python` is a 1-line stub
9. **Narrower provider matrix** — 4 provider kinds, no prompt caching, no CLI/OAuth providers

### Recommendation

Port **55 features** across **8 workstreams** in **7 phases**. Estimated **~24,500 LOC net new Rust** plus ~2,900 LOC of tests, delivered over **7 quarters** with 2–4 contributors, or **~5 quarters** with 4–6.

**Do NOT port** OpenCrabs' *unapproved autonomous self-modification*. Phoenix's approval-gated evolution engine is strictly better and is a Phoenix differentiator. Port OpenCrabs' **feedback ledger** (the *signal source*) into Phoenix's evolution engine (the *decision procedure*), and keep the promotion gate.

**Highest ROI first:** Cron scheduler → Brain files → Lazy tool tiering → Feedback ledger + self-heal detectors → Channels. These five deliver ~60% of the perceived gap for ~25% of the effort.

---

## 2. Sources & Method

### 2.1 OpenCrabs — inspected

| Artifact | What was read |
|---|---|
| `README.md` (5,902 lines) | Full feature matrix: providers, channels, multimodal, brain system, `/goal`, cron, epistemic engine, decision cache, safety gates, commands, dynamic tools, tool system, benchmarks |
| `src/docs/reference/ARCHITECTURE_2026_04_14.md` | 10 mermaid diagrams: high-level, self-healing engine, RSI, provider fallback, Qwen OAuth rotation, tool loop, sub-agents/teams, data layer, channel integration, A2A protocol |
| `src/docs/reference/BRAIN_CONSTITUTION.md` (717 lines) | Full directive lifecycle: brain file inventory, core vs contextual, skills, commands, tools, cron guidance, harness assembly order, compaction semantics, RSI taxonomy, 12 known gaps, maintenance protocol |
| `src/docs/start/OPENCRABS.md` | Personal-assistant setup, two-phone WhatsApp pattern, safety posture, workspace layout, periodic-checks pattern |
| `src/brain/tools/catalog.rs` (12,970 B) | Exact `CORE_TOOLS` (24 names) and `EXTENDED_TOOL_INVENTORY` (8 categories, ~60 names), tiering semantics, `is_protected_builtin`, `tool_category` |
| `src/cron/schedule_util.rs` | 5-field cron format, seconds-field prepending, DOW 1-7=Sun-Sat, timezone wall-clock→UTC conversion, `next_run_utc`, `format_upcoming` |
| `src/decisions/mod.rs` | Decision-pyramid L1 exact-decision reuse: canonicalization + key derivation, DB-free by design |
| `src/brain/tools/epistemic.rs` (32,287 B) | `Confidence` enum, `Belief`, `Source`, `EpistemicStore`, `add_belief` contradiction/archive, `decay`, `touch_belief`, `backfill_from_content`, `delete_cold_beliefs` |
| `src/memory/symbol_extractor.rs` (13,382 B) | tree-sitter AST extraction: symbols, call edges, impl-block recursion, receiver-qualified callee normalization, enum-variant noise filtering |
| `src/docs/start/ONBOARDING.md`, `src/docs/reference/DECISIONS.md`, `src/docs/reference/DYNAMIC_WORKFLOWS.md` | Referenced via README index (not fetched) |
| GitHub tree API | Full recursive file listing — 2,176 blobs; 291 files under `src/brain/`, 182 under `src/channels/`, 150 under `src/tui/`, 31 under `src/db/` |

### 2.2 Phoenix — inspected

Full source read of all 29 crates by two independent exploration passes, plus `docs/PHOENIX_ARCHITECTURE.md`, `docs/FEATURE_PARITY_MATRIX.md`, `docs/IMPLEMENTATION_ROADMAP.md`, `docs/ALPHA_FEATURE_INVENTORY.md`, `contracts/alpha-parity.md` (959 route rows), `phoenix.toml.example` (297 lines), `README.md`.

**Verified by source, not assumed:**

- `crates/phoenix-a2a/src/lib.rs` → 1 line: `// crates/phoenix-a2a/src`
- `crates/phoenix-python/src/lib.rs` → 1 line: `// crates/phoenix-python/src`
- No cron expression parser anywhere in `crates/` (grep → 0 hits)
- `phoenix_models::adapters` streaming parsers: `stream_openai`, `stream_anthropic`, `stream_ollama` — **no Gemini streaming**
- `phoenix_memory::MemoryService::consolidate()` → stub, always returns 0
- `phoenix-pipeline` (11 hooks, 1,150 LOC) → **not wired into `phoenix-agent`**
- `phoenix_models::ChatResponse.latency_ms` → recorded as `0` on all paths
- `phoenix-sandbox` → 3 OS backends (Windows restricted token 1,044 LOC / Linux bwrap 184 / macOS seatbelt 128) + egress proxy (725 LOC)

### 2.3 Method

1. Enumerate every OpenCrabs feature from README + architecture + brain constitution + tool catalog.
2. Enumerate every Phoenix capability from source (not docs — docs are stale in places).
3. Diff → classify each OpenCrabs feature as **PRESENT** / **PARTIAL** / **ABSENT** / **PHOENIX-STRONGER** / **DELIBERATELY-EXCLUDED**.
4. For ABSENT/PARTIAL: size it, find the Phoenix landing zone, specify the contract, and write acceptance criteria.
5. Sequence by (impact × confidence ÷ effort) with dependency ordering enforced.

---

## 3. Gap Matrix — Master View

Legend: **P0** = blocking for autonomous operation · **P1** = high value · **P2** = nice-to-have · **P3** = speculative
Effort: **S** ≤ 500 LOC · **M** 500–2,000 · **L** 2,000–6,000 · **XL** > 6,000

| ID | Feature | OpenCrabs | Phoenix | Sev | Effort | Phase |
|---|---|---|---|---|---|---|
| **CHANNELS** ||||||
| F-01 | Channel Manager core (session binding, allowlists, `respond_to`, outbox, dedup) | ✅ `src/channels/` (182 f) | ❌ | **P0** | **L** | 3 |
| F-02 | Telegram bot (DMs, groups, media, rich messages, reactions) | ✅ `src/channels/telegram/` (48 f) | ❌ | **P0** | **XL** | 3 |
| F-03 | Discord bot (tool cards, slash commands, components, threads) | ✅ `src/channels/discord/` (34 f) | ❌ | P1 | **XL** | 3 |
| F-04 | Slack bot (Socket Mode, Block Kit, external upload) | ✅ `src/channels/slack/` (21 f) | ❌ | P1 | **L** | 3 |
| F-05 | WhatsApp (QR pairing, native voice, blocklist, newsletter) | ✅ `src/channels/whatsapp/` (39 f) | ❌ | P2 | **XL** | 3 |
| F-06 | Trello (tool-only, 22 actions) | ✅ `src/channels/trello/` | ❌ | P3 | M | 4 |
| F-07 | Signal / Google Chat | ✅ (per `OPENCRABS.md`) | ❌ | P3 | M | 4 |
| F-08 | Generic webhook channel (extends `POST /api/webhooks/github`) | 🟡 | 🟡 | P1 | S | 3 |
| **SCHEDULING** ||||||
| F-09 | Cron expression parser (5-field, TZ-aware, DST) | ✅ `src/cron/schedule_util.rs` | ❌ | **P0** | **S** | 1 |
| F-10 | Cron scheduler loop + job store + `cron_manage` tool | ✅ `src/cron/` (6 f) | ❌ | **P0** | **M** | 1 |
| F-11 | Per-job session, provider/model override, delivery target | ✅ | ❌ | P1 | M | 1 |
| F-12 | Workflow trigger firing loop (`workflow_triggers.kind='cron'`) | 🟡 manual only | 🟡 | P1 | S | 1 |
| **DIRECTIVES** ||||||
| F-13 | Brain file system (9 files, core/contextual, `> Owns:` headers) | ✅ `src/brain/` | ❌ | **P0** | **L** | 1 |
| F-14 | `load_brain_file` tool + contextual index in prompt | ✅ | ❌ | P0 | S | 1 |
| F-15 | Brain file safety (append-only, backups, shrink guard) | ✅ `tools/brain_file_safety.rs` | ❌ | P1 | M | 1 |
| F-16 | Brain template sync (upstream fetch, append-only diff) | ✅ `src/brain/self_update.rs` | ❌ | P2 | M | 2 |
| F-17 | Slash command catalog (`commands.toml`, ~23 built-in) | ✅ `src/brain/commands.rs` | 🟡 7 hardcoded | **P0** | **M** | 1 |
| F-18 | Command projection to channel slash-command lists | ✅ `discord/commands.rs` | ❌ | P2 | S | 3 |
| F-19 | Dynamic tools (`tools.toml`, runtime HTTP/shell tools) | ✅ `tools/dynamic/` | ❌ | P1 | **M** | 2 |
| F-20 | Lazy tool tiering + `tool_search` + name-only inventory | ✅ `tools/catalog.rs` | ❌ | **P0** | **M** | 1 |
| F-21 | Tool-name self-heal (fuzzy resolver) | ✅ `tools/tool_name_heal.rs` | ❌ | P2 | S | 2 |
| F-22 | Project-directive discovery (`CLAUDE.md`, `.cursorrules`, …) | 🟡 directive-only | ❌ | P2 | M | 2 |
| **SELF-HEAL / RSI** ||||||
| F-23 | Feedback ledger (tool exec, user corrections, provider errors) | ✅ `feedback.db` | ❌ | **P0** | **M** | 2 |
| F-24 | Phantom tool-call detection (6 languages) | ✅ `phantom_lang/{en,es,fr,id,pt,ru}.toml` | ❌ | P1 | **M** | 2 |
| F-25 | Gaslighting preamble stripping | ✅ `gaslighting.rs` | ❌ | P1 | S | 2 |
| F-26 | Text repetition detection → cancel + retry | ✅ `repetition.rs` | 🟡 unwired hook | P1 | S | 2 |
| F-27 | Tool loop detection (4–8 repeats → break) | ✅ `tool_repeat.rs` | 🟡 unwired hook | P1 | S | 2 |
| F-28 | XML tool-call recovery → synthesize ToolUse | ✅ `bare_tool_call_extractor.rs` | ❌ | P1 | M | 2 |
| F-29 | Provider rotation continuation prompt | ✅ `rotation` | ❌ | P1 | S | 2 |
| F-30 | Emergency compaction on prompt-too-long | 🟡 | 🟡 | P1 | S | 2 |
| F-31 | Sticky fallback swap + swap event | ✅ `fallback.rs` | 🟡 single-hop | P2 | M | 2 |
| F-32 | Decision cache (L1 exact-decision reuse ring) | ✅ `src/decisions/` | ❌ | P2 | **M** | 2 |
| F-33 | Epistemic engine (beliefs, confidence, decay, contradiction) | ✅ `epistemic.rs` | ❌ | P2 | **L** | 2 |
| F-34 | RSI agent (autonomous brain edits + Mission Control inbox) | ✅ `src/brain/rsi*.rs` (9 f) | 🟡 approval-gated evolution | P2 | **L** | 2 |
| F-35 | Upstream template sync / dedup scan / cold-fact prune | ✅ | 🟡 partial (curator) | P3 | M | 2 |
| **MEMORY** ||||||
| F-36 | FTS5 keyword index | ✅ | ❌ | **P0** | **M** | 5 |
| F-37 | Vector index (sqlite-vec) + persisted embeddings | ✅ `vector_search.rs` | ❌ | **P0** | **L** | 5 |
| F-38 | RRF hybrid fusion | ✅ `search.rs` | 🟡 cosine rerank | **P0** | M | 5 |
| F-39 | Chunking + per-chunk vectors | ✅ `chunker.rs` | ❌ | P1 | M | 5 |
| F-40 | Index freshness (refresh on write **and** on search) | ✅ `freshness.rs` | ❌ | P1 | M | 5 |
| F-41 | Daily logs (`memory/YYYY-MM-DD.md` auto-summaries) | ✅ | ❌ | P1 | M | 5 |
| F-42 | Embedding modes (local / API / FTS-only) + VPS autodetect | ✅ `embedding_config.rs` | 🟡 | P1 | M | 5 |
| F-43 | Memory consolidation (real, not stub) | ✅ `consolidation` | ❌ stub returns 0 | P1 | M | 5 |
| F-44 | Code graph (tree-sitter symbols + call edges) | ✅ `symbol_extractor.rs` | 🟡 regex heuristic | P1 | **L** | 5 |
| F-45 | Memory recall benchmark harness (precision@2 etc.) | ✅ `src/eval/recall.rs` | 🟡 | P2 | M | 5 |
| **MULTIMODAL** ||||||
| F-46 | Voice STT (Groq / OpenAI-compat / Voicebox / local whisper.cpp) | ✅ `channels/voice/` | ❌ | P1 | **L** | 4 |
| F-47 | Voice TTS (OpenAI / OpenAI-compat / Voicebox / local Piper) | ✅ | ❌ | P1 | **L** | 4 |
| F-48 | STT/TTS fallback chains + OGG/Opus normalization | ✅ | ❌ | P2 | M | 4 |
| F-49 | Browser automation over CDP (9 verbs) | ✅ `tools/browser/` (16 f) | ❌ | P1 | **L** | 4 |
| F-50 | Web scrape / extract / sitemap / markdown export | ✅ `tools/web_scrape/` (8 f) | ❌ | P1 | **L** | 4 |
| F-51 | Document parsing (13 formats, native Rust) | ✅ `tools/doc_parser.rs` | ❌ | P1 | **L** | 4 |
| F-52 | Document generation (XLSX/DOCX/PDF/PPTX, styled) | ✅ `tools/doc_gen/` | ❌ | P2 | **XL** | 4 |
| F-53 | Video analysis (Gemini multimodal) | ✅ `analyze_video.rs` | ❌ | P3 | M | 4 |
| F-54 | PDF → page images (scanned PDFs) | ✅ `pdf_to_images.rs` | ❌ | P3 | S | 4 |
| **PROVIDERS** ||||||
| F-55 | Prompt caching (Anthropic native, OpenAI, Qwen, Xiaomi) | ✅ ~87% efficiency | ❌ | **P0** | **M** | 6 |
| F-56 | Per-provider `context_window` + auto-compaction 65/90% | ✅ | 🟡 model-level | P1 | M | 6 |
| F-57 | Per-provider `vision_model` / `generation_model` pinning | ✅ | ❌ | P1 | M | 6 |
| F-58 | Per-provider timeouts (`timeout_secs`, `stream_idle_timeout_secs`) | ✅ | 🟡 single `timeout_ms` | P1 | S | 6 |
| F-59 | Gemini streaming | ✅ | ❌ explicit error | P1 | M | 6 |
| F-60 | CLI providers (Claude CLI / OpenCode CLI / Codex CLI / Qwen Code) | ✅ 4 files | ❌ | P2 | **L** | 6 |
| F-61 | OAuth providers + multi-account rotation (Qwen) | ✅ `provider/qwen.rs` | ❌ | P2 | **L** | 6 |
| F-62 | Live model discovery from provider APIs | ✅ `provider/model_fetch.rs` | 🟡 static table | P2 | M | 6 |
| F-63 | Provider matrix expansion (Copilot, MiMo, MiniMax, GLM, Kimi, OpenRouter) | ✅ 15+ | 🟡 4 kinds | P2 | **L** | 6 |
| F-64 | Session-scoped provider/model persistence | ✅ | 🟡 | P2 | S | 6 |
| **OPS / UX** ||||||
| F-65 | Usage dashboard + session auto-categorization + cache efficiency | ✅ `src/usage/` (7 f) | 🟡 counters | P1 | **L** | 7 |
| F-66 | Config hot-reload (file watcher) | ✅ `toml_hot_reload.rs` | ❌ | P1 | M | 7 |
| F-67 | Natural-language config editing (`config_manager` tool) | ✅ `config_tool.rs` | ❌ | P2 | M | 7 |
| F-68 | Onboarding wizard (TUI) | ✅ `tui/onboarding/` (24 f) | 🟡 `setup`+`doctor` | P2 | **L** | 7 |
| F-69 | TUI parity (mission control, profiles/skills dialogs, themes, mouse) | ✅ `src/tui/` (150 f) | 🟡 682 LOC | P2 | **XL** | 7 |
| F-70 | Self-update / `evolve` (binary swap + restart) | ✅ `tools/evolve/` (12 f) | ❌ | P2 | **L** | 7 |
| F-71 | Service install + watchdog (systemd/launchd) | ✅ `src/scripts/` | ❌ | P3 | M | 7 |
| F-72 | `doctor --fix` (repair stuck cron, stale markers, perms) | ✅ `cli/doctor_fix.rs` | 🟡 `doctor` read-only | P2 | M | 7 |
| F-73 | Secret `zeroize` on drop + `[REDACTED]` in debug | ✅ | 🟡 `Redactor` | P1 | S | 7 |
| F-74 | Approval policy modes (`ask` / `auto-session` / `auto-always`) | ✅ | 🟡 | P1 | S | 7 |
| F-75 | Safety gates directory (`~/.opencrabs/safety/`) | ✅ | 🟡 execpolicy | P2 | M | 7 |
| F-76 | Profiles with isolated workspaces (not just config layering) | ✅ | 🟡 config-only | P2 | M | 7 |
| F-77 | Sources footer harvested from search tool output | ✅ `sources_footer.rs` | 🟡 | P3 | S | 7 |
| F-78 | Hash-verified file edits (`hashline_edit`) | ✅ `hashline/` | ❌ | P2 | M | 2 |
| F-79 | Notebook / code-exec tools | ✅ | ❌ `phoenix-python` stub | P3 | **L** | 4 |
| F-80 | Security eval harness (Docker + attacks.jsonl) | ✅ `src/eval/security-eval/` | 🟡 | P3 | M | 5 |

### 3.1 Where Phoenix is already stronger — do not regress

| Area | Phoenix advantage | OpenCrabs equivalent |
|---|---|---|
| **Governance & auth** | Full RBAC (`owner/admin/operator/viewer`), Argon2id, PATs, session signing, owner-scoped resources, 403-vs-404 semantics | Local allowlists only |
| **OS sandbox** | 3 real backends (Windows restricted token + job object, Linux bwrap, macOS seatbelt) + egress proxy (725 LOC) | None — relies on approvals |
| **Exec policy** | Codex-compatible `.rules` DSL: prefix/network/host-executable rules, layered operator/user/project | `approval_policy` enum |
| **Change tracking** | Git-renderable turn diffs (LCS, rename detection, blob OIDs), artifact lineage, side-effect journal | `file_versions` tool |
| **Self-evolution** | Dataset-driven, holdout-split, promotion gate, rollback, immutable history | Autonomous, no approval |
| **Domain model** | Projects (60 routes), groups (58), capability mesh, swarms, workflows (60) | Flat sessions |
| **Interop** | MCP **client + server** | A2A only |
| **API surface** | ~400 routes, SSE, app-server JSON-RPC | CLI + TUI only |
| **Web client** | `apps/web` served by Rust | none |
| **Observability** | 21 named metrics, OTLP/HTTP exporter, `EventKind` (43 variants) | Logging + `usage_ledger` |

---

## 4. Detailed Feature Specifications

Each spec: **Source** (OpenCrabs file) → **Gap** → **Design** (Phoenix) → **Contracts** → **Acceptance**.

---

### 4.1 WORKSTREAM A — Scheduler (Phase 1)

> **Why first:** OpenCrabs' `/goal` + cron + HEARTBEAT pattern is the core of "autonomous agent". Phoenix stores cron rows but **never fires them** — a correctness bug, not just a missing feature.

#### F-09 — Cron expression parser

**Source:** `src/cron/schedule_util.rs`
**Gap:** `grep -r "cron" crates/` → 0 parser hits. `thread_scheduled_tasks.kind='cron'` and `workflow_triggers.kind='cron'` rows store `{"expression":"0 3 * * *"}` that nothing evaluates.

**Design:** New crate `crates/phoenix-cron`.

```rust
// crates/phoenix-cron/src/lib.rs
pub struct CronSchedule { expr: String, tz: chrono_tz::Tz, fields: CronFields }
pub struct CronFields { minute: u64, hour: u64, dom: u64, month: u64, dow: u64 }

impl CronSchedule {
    pub fn parse(expr: &str, tz: &str) -> Result<Self, CronError>;
    pub fn next_after(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>>;
    pub fn next_n(&self, after: DateTime<Utc>, n: usize) -> Vec<DateTime<Utc>>;
    pub fn matches(&self, at: DateTime<Utc>) -> bool;
}
pub enum CronError { Empty, TooManyFields(&'static str), BadField{field:&'static str,value:String}, BadRange{..}, UnknownTimezone(String) }
```

**Semantics (must match OpenCrabs exactly to avoid operator surprise):**
- 5-field expression: `min hour dom mon dow`. Seconds field is **prepended** as `0`.
- `@daily` / `@hourly` macros are **rejected** (because `"0 @daily"` is invalid for the `cron` crate) → surface a clear `CronError::BadField` with a hint.
- DOW: `1-7 = Sun..Sat`; `0` rejected. Names `Sun`–`Sat`, `Mon`–`Fri`, `Jan`–`Mar` accepted.
- Timezone: schedule evaluated in the job's **wall clock**, converted to UTC for storage/comparison → DST-correct.
- Support `*`, `a-b`, `a-b/n`, `*/n`, lists `a,b,c`.

**Config:** none (runtime-supplied). Reject > 64 fields / > 512-byte expression.

**Acceptance:**
- `next_after` for `0 3 * * *` in `America/New_York` yields 03:00 local across the 2026-03-08 DST spring-forward (07:00 UTC) and 2026-11-01 fall-back (06:00 UTC).
- `0 3 * * 0` in `UTC` fires on Sundays only; `0 3 * * 7` fires on Saturdays only.
- `*/15 * * * *` yields 4 entries/hour; `0 0 1 1 *` yields Jan 1 00:00 local.
- `0 3 * * mon-fri` yields weekdays only.
- Malformed: `""`, `"* * *"`, `"99 * * * *"`, `"0 3 * * 0"`, `"@daily"` → typed errors, never panic.

---

#### F-10 — Cron scheduler + `cron_manage` tool

**Source:** `src/cron/{mod,scheduler,pipeline,trigger,send_scope}.rs`
**Gap:** no scheduler, no job store, no fire path.

**Design:** `crates/phoenix-cron` gains `scheduler.rs`; job state lives in Phoenix's existing SQLite (ADR-003: SQLite-only).

**New migration `0028_cron_jobs.sql`:**
```sql
CREATE TABLE cron_jobs (
  id            TEXT PRIMARY KEY,
  owner_id      TEXT,                       -- ownership scoping (ADR-005)
  name          TEXT NOT NULL,
  expression    TEXT NOT NULL,
  timezone      TEXT NOT NULL DEFAULT 'UTC',
  prompt        TEXT NOT NULL,
  session_mode  TEXT NOT NULL DEFAULT 'new',   -- new | reuse
  model_id      TEXT,                            -- optional provider/model override
  deliver_to    TEXT,                            -- channel target; NULL = store only
  enabled       INTEGER NOT NULL DEFAULT 1,
  next_run_at   TEXT,                            -- UTC RFC3339
  last_run_at   TEXT,
  last_status   TEXT,                            -- ok | error | skipped
  last_error    TEXT,
  run_count     INTEGER NOT NULL DEFAULT 0,
  created_at    TEXT NOT NULL,
  updated_at    TEXT NOT NULL
);
CREATE INDEX idx_cron_jobs_next ON cron_jobs(enabled, next_run_at);
CREATE TABLE cron_job_runs (
  id           TEXT PRIMARY KEY,
  job_id       TEXT NOT NULL REFERENCES cron_jobs(id) ON DELETE CASCADE,
  thread_id    TEXT,
  run_id       TEXT,
  status       TEXT NOT NULL,      -- started | completed | failed | skipped
  error        TEXT,
  started_at   TEXT NOT NULL,
  ended_at     TEXT
);
```

**Scheduler loop** — runs inside the existing `phoenix-api` server process as a `tokio::spawn`ed task, started when `[scheduler] enabled = true`:
1. Tick every 30 s (`tokio::time::interval`).
2. `SELECT … WHERE enabled=1 AND next_run_at <= now()`.
3. For each job: create a **new thread** (`session_mode='new'`) or reuse the bound thread; enqueue the `prompt` as a user message; run through the **same `AgentRunner`** as interactive turns (no privileged path).
4. Write `cron_job_runs` row; update `last_run_at`/`last_status`; recompute `next_run_at`.
5. **Failure isolation:** a job failure never stops the loop; `last_error` recorded; the job is not disabled automatically (avoids silent death) but is surfaced in `phoenix doctor`.
6. **Overlap guard:** if `next_run_at` is more than 1 h in the past, skip-ahead to the next future occurrence rather than firing a storm of backlogs.
7. **Crash safety:** `next_run_at` is advanced **before** dispatch (write-ahead) so a crash mid-run does not double-fire. A stuck row is repaired by `phoenix doctor --fix` (F-72).

**`cron_manage` tool** (agent-facing, mirrors `cron_manage`):
```
actions: list | create | update | delete | enable | disable | run_now | status
```
`create` returns the **next 3 fire times in the job's timezone** (mirrors OpenCrabs' `format_upcoming`) — the cheapest guard against the day-of-week footgun.

**API:**
```
GET    /api/cron/jobs
POST   /api/cron/jobs
GET    /api/cron/jobs/{id}
PATCH  /api/cron/jobs/{id}
DELETE /api/cron/jobs/{id}
POST   /api/cron/jobs/{id}/run
GET    /api/cron/jobs/{id}/runs
GET    /api/cron/status
```

**CLI:**
```
phoenix cron list | show <id> | create --expr "0 3 * * *" --tz America/New_York --prompt "..." 
        | update <id> | delete <id> | enable <id> | disable <id> | run <id> | status
```

**Config:**
```toml
[scheduler]
enabled = true
tick_seconds = 30
timezone = "UTC"            # default job timezone
max_concurrent_jobs = 4
run_timeout_secs = 3600
catch_up = false            # fire missed runs on restart?
```

**Acceptance:** a job with `*/1 * * * *` fires ≥ 2 times in 3 minutes in an integration test with a fake clock; the fired turn is visible in `GET /api/threads/{id}/messages`; a job whose prompt raises a tool error records `status='failed'` and the scheduler continues with the next job; `doctor --fix` clears a `next_run_at` stuck 24 h in the past.

---

#### F-11 — Per-job session + delivery target

**Source:** `src/cron/send_scope.rs`, `src/cron/pipeline.rs`
**Design:** `session_mode='new'` → fresh thread per run; `reuse` → bound thread. `deliver_to` is a channel target string resolved by the F-01 Channel Manager (`channel:target`, e.g. `telegram:12345`). When `deliver_to` is null, the result is stored and readable via `GET /api/cron/jobs/{id}/runs`. Delivery failures are recorded on the run row, never raised into the agent turn.

---

#### F-12 — Fire `workflow_triggers` from the same scheduler

**Gap:** `workflow_triggers` has `kind='cron'` + `pattern` + `due_at`, but `POST /api/workflows/triggers/{id}/fire` is manual-only.
**Design:** the F-10 loop also evaluates `workflow_triggers` rows whose `kind='cron'` and `pattern` parses via `CronSchedule`; firing reuses the existing workflow trigger machinery (which already exists — `triggers/{due,arm,disarm,fire}`). Add `POST /api/workflows/triggers/{id}/preview` returning the next 3 fire times.

---

### 4.2 WORKSTREAM B — Directive System (Phase 1)

> **Why:** OpenCrabs' *entire* personality/governance model is 9 markdown files. Phoenix has one flat `config.system_prompt` string. Porting this gives Phoenix per-workspace personality, user profile, hard rules, coding standards, security policy, and boot behavior — all editable without a rebuild, all hot-reloadable.

#### F-13/F-14 — Brain files + `load_brain_file`

**Source:** `src/brain/prompt_builder.rs`, `src/brain/agent/context.rs`, `src/brain/brain_sections.rs`, `src/brain/tools/load_brain_file.rs`
**Gap:** none of this exists.

**Design:** new crate `crates/phoenix-brain`.

```
$PHOENIX_HOME/brain/
  SOUL.md        core      — personality & voice
  USER.md        core      — user profile, preferences, corrections
  AGENTS.md      core      — workspace process + enforced hard rules
  CODE.md        contextual — coding standards
  TOOLS.md       contextual — tool usage patterns & pitfalls
  SECURITY.md    contextual — security policy
  MEMORY.md      contextual — durable knowledge
  BOOT.md        contextual — startup & self-maintenance
  HEARTBEAT.md   contextual — periodic checklist
```

**Prompt assembly order** (matches OpenCrabs exactly — order is load-bearing for attention decay):
```
1. BRAIN_PREAMBLE          (compiled constant: tool protocol, formatting, safety)
2. USER.md                 (full)
3. Available Context Files index   (names + one-line `Owns:` description, NOT full content)
4. Available Commands & Skills index
5. Runtime info            (model, provider, cwd, version, OS, compiled features)
6. Skills section
7. SOUL.md                 (full)
8. AGENTS.md               (full, LAST — hard rules nearest the generation point)
+ per-turn: recently accessed paths anchor, active plan reminder
```

**Core vs contextual:** core files are injected in full every turn; contextual files appear **only as an index** in the system prompt and are fetched by the agent via the `load_brain_file` tool. This is the single highest-leverage token optimization in OpenCrabs' design (see F-20).

**`> Owns:` header** — every brain file template begins with a one-line ownership declaration so rules have exactly one home and the evolution engine knows where to route a change:
```markdown
> **Owns:** workspace process + enforced hard rules / safety gates
```

**New types:**
```rust
// crates/phoenix-brain/src/lib.rs
pub enum BrainFileRole { Core, Contextual }
pub struct BrainFile { pub name: String, pub role: BrainFileRole, pub path: PathBuf, pub owns: String, pub bytes: usize }
pub struct BrainContext { pub files: Vec<BrainFile>, pub missing: Vec<String> }
pub fn discover(root: &Path) -> BrainContext;
pub fn build_system_brain(ctx: &BrainContext, runtime: &RuntimeInfo) -> String;
pub fn load_brain_file(root: &Path, name: &str) -> Result<String, BrainError>;
pub fn seed_templates(root: &Path) -> SeedReport;  // never overwrites edited files
```

**Tool:** `load_brain_file(name)` — returns file content as a tool result. **No dedup across turns** (the agent's own history is the cache — matches OpenCrabs' deliberate design).

**Config:**
```toml
[brain]
enabled = true
root = "brain"                       # relative to PHOENIX_HOME
core_files = ["SOUL.md", "USER.md", "AGENTS.md"]
contextual_files = ["CODE.md", "TOOLS.md", "SECURITY.md", "MEMORY.md", "BOOT.md", "HEARTBEAT.md"]
preamble = "default"                 # default | minimal | custom
preamble_path = "brain/PREAMBLE.md"
max_bytes_per_file = 32768
index_only_contextual = true         # false = inject full content (OpenCrabs-off mode)
```

**Acceptance:** (1) `SOUL.md` content is present in the assembled prompt verbatim; (2) `CODE.md` content is **not** in the assembled prompt but `CODE.md` appears in the Available Context Files index; (3) `load_brain_file("CODE.md")` returns the file; (4) `AGENTS.md` appears **after** `SOUL.md` in the assembled prompt; (5) `seed_templates` does not overwrite a user-edited file; (6) editing `SOUL.md` on disk changes the next turn's prompt with no restart.

---

#### F-15 — Brain file safety

**Source:** `src/brain/tools/brain_file_safety.rs`, `src/brain/toml_merge.rs`
**Design:**
- **Append-only default:** a write that *shrinks* a brain file requires `cleanup_intent=true` + operator approval.
- **Backup rotation:** max 5 backups per file, max 7 days, stored under `brain/.backups/`.
- **Empty-section strip at read time:** remove header stubs (heading with no body) from the *loaded view*; disk unchanged.
- **Ownership map enforcement:** CI test asserting no rule is duplicated across two brain files (OpenCrabs runs 15 such guard tests).

---

#### F-17 — Slash command catalog

**Source:** `src/brain/commands.rs`, `src/brain/tools/slash_command.rs`
**Gap:** Phoenix TUI has 7 hardcoded commands (`/help /clear /model /approvals /diff /quit /exit`); there is no extensible catalog, no user-defined commands, and no API for them.

**Design:** `crates/phoenix-brain` gains `commands.rs`. Commands live in `$PHOENIX_HOME/commands.toml`:
```toml
[[commands]]
name = "security-audit"
description = "Run a security review of the current diff"
action = "prompt"                 # prompt | system
prompt = "Review the current working tree diff for security issues. Use the security-audit skill."
review_gate = true                # present output and wait for explicit approval
```
**Built-ins** (port OpenCrabs' ~23, keeping Phoenix's existing 7 and adding ~16):
`/help /clear /model /approvals /diff /quit /exit` (existing) plus `/compact /context /usage /memory /skills /tools /channels /cron /goal /plan /checkpoint /artifacts /effects /profile /doctor /new /resume /fork /review /cost /sources`.

**API:** `GET /api/commands` (catalog, alias- and owner-scoped), `POST /api/commands` (create), `PATCH|DELETE /api/commands/{name}`.
**CLI:** `phoenix commands list|add|remove|show`.
**Acceptance:** `/security-audit` in the TUI runs the prompt; `review_gate = true` parks the turn awaiting approval even with auto-approve on; a user command appears in the TUI `/` autocomplete within one turn of creation; commands are owner-scoped (another principal cannot see them).

---

#### F-20 — Lazy tool tiering + `tool_search`  ⭐ **HIGH ROI**

**Source:** `src/brain/tools/catalog.rs` — 24 `CORE_TOOLS`, ~60 `EXTENDED_TOOL_INVENTORY` names in 8 categories, `LAZY_TOOLS_PROMPT`, `tool_inventory_prompt(headless)`.
**Gap:** all ~21 Phoenix tools are sent in every request. Phoenix has *more* tools than OpenCrabs' core set (21 > 24 roughly comparable) but **no tiering**.

**Measured benefit (OpenCrabs' own numbers):** all ~95 tool schemas cost ~20k tokens per request. Tiering to a ~24-tool core cuts that dramatically.

**Design:** `crates/phoenix-tools` gains `catalog.rs`:
```rust
pub const CORE_TOOLS: &[&str] = &[
    "fs_read", "fs_write", "apply_patch", "fs_list_dir", "fs_find", "fs_grep",
    "shell_exec", "exec_command", "write_stdin",
    "web_search", "memory_read", "memory_write",
    "update_plan", "skill", "skill_manage", "code_index", "capability",
    "load_brain_file", "tool_search",
];
pub const EXTENDED_TOOL_INVENTORY: &[(&str, &[&str])] = &[
    ("agents",     &["delegate_to_<bot>", "spawn_subagent_to_<bot>", "list_subagents", "collect_subagent", "message_agent"]),
    ("channels",   &["telegram_send", "discord_send", "slack_send", "whatsapp_send", "trello_send"]),
    ("browser",    &["browser_navigate", "browser_click", "browser_type", "browser_eval", "browser_content", "browser_screenshot", "browser_wait", "browser_find", "browser_close"]),
    ("media",      &["generate_image", "analyze_image", "analyze_video"]),
    ("documents",  &["generate_document", "parse_document", "pdf_to_images"]),
    ("research",   &["deep_research", "web_scrape"]),
    ("system",     &["self_improve", "evolve", "cron_manage", "feedback_record", "feedback_analyze"]),
    ("utility",    &["decide_cached", "session_search", "cron_manage", "goal_manage"]),
];
pub fn is_core(name: &str) -> bool;
pub fn tool_category(name: &str) -> &'static str;
pub fn tool_access_prompt(headless: bool) -> String;
```

**Mechanics:**
1. `ToolRegistry::specs()` gains `specs_filtered(active: &HashSet<String>) -> Vec<ToolSpec>`.
2. The agent tracks `active_extended: HashSet<String>` per run; `tool_search(query)` returns the matching tool's schema and **activates** it for the remainder of the run/session.
3. The system prompt gets a flat, **name-only** inventory (grouped by category) — ~60 names ≈ 400 tokens vs ~20k for full schemas. This is the "the model never sees even the names otherwise, so it would claim a capability is missing" fix.
4. `tool_search` uses Phoenix's existing `search::fuzzy_score` for matching (reuse, don't duplicate).
5. `headless` mode (daemon, cron, sub-agents) filters interactive-only tools from the advertised roster — an honesty law: never advertise a tool the surface cannot register.

**Config:**
```toml
[tools]
lazy_tools = true
core_tools = ["fs_read", "fs_write", ...]      # override the default core set
tool_search_max_results = 5
```

**Acceptance:** (1) a request with `lazy_tools=true` sends ≤ 25 tool schemas; (2) `tool_search("send a telegram photo")` returns the `telegram_send` schema and the next request includes it; (3) the name-only inventory is present in the prompt and contains no tool unavailable in the current surface; (4) a test asserts every name in `EXTENDED_TOOL_INVENTORY` is a real registered tool and not in `CORE_TOOLS` (OpenCrabs' `tool_inventory_names_are_extended_not_core` guard, ported).

---

#### F-19 — Dynamic tools (`tools.toml`)

**Source:** `src/brain/tools/dynamic/{mod,loader,tool}.rs`
**Gap:** Phoenix's extensibility is MCP (stdio servers) and in-process Rust plugins. A user cannot declare a tool in a file.

**Design:** `crates/phoenix-tools` gains `dynamic.rs`.
```toml
[[tools.dynamic]]
name = "jira_create_issue"
description = "Create a Jira issue"
risk = "external"
timeout_ms = 15000
input_schema = { type = "object", properties = { project = { type = "string" } }, required = ["project"] }

[tools.dynamic.executor]
type = "http"                              # http | command
method = "POST"
url = "https://example.atlassian.net/rest/api/3/issue"
headers = { Authorization = "env:JIRA_TOKEN" }
body_template = '{"fields":{"project":{"key":"{{project}}"}}}'
```
**Executors:** `http` (templated request, SSRF-checked via the existing `phoenix_security::EgressPolicy`) and `command` (allowlisted executable, run inside the OS sandbox).
**Registration:** merged into `ToolRegistry` at startup, participates in core/extended tiering (F-20).
**Safety:** `risk` must be declared; a dynamic tool with no `input_schema` is rejected; `command` executors must be in `[tools] shell_allowlist`.
**API:** `GET/POST /api/tools/dynamic`, `DELETE /api/tools/dynamic/{name}`.
**Acceptance:** a declared HTTP tool appears in `GET /api/tools`, can be called end-to-end, its arguments are schema-validated, and an SSRF-blocked URL is refused with the egress reason.

---

### 4.3 WORKSTREAM C — Self-Healing, Feedback & Decision (Phase 2)

> **Why:** This is OpenCrabs' most distinctive engineering. Phoenix's `phoenix-pipeline` already contains 11 well-built hooks (`LoopDetectionHook`, `CircuitBreakerHook`, `ContextWindowHook`, `TokenBudgetHook`, `ReadBeforeWriteHook`, `ToolOutputBudgetHook`, `InputSanitizationHook`, `TrajectoryHook`, `MemoryContextHook`, `SkillIndexHook`, `TurnAbortGuardHook`) that are **built but never wired into `phoenix-agent`**. F-23→F-31 is mostly *wiring plus five new detectors*, not new architecture.

#### F-23 — Feedback ledger

**Source:** OpenCrabs uses a **separate** `feedback.db`. Phoenix's ADR-003 says SQLite-only — so use a **separate SQLite file** (still SQLite, still local) or a table set. **Decision: separate file `feedback.db`**, matching OpenCrabs, so a ledger corruption cannot take down the main store.

```sql
-- feedback.db
CREATE TABLE feedback_events (
  id          TEXT PRIMARY KEY,
  kind        TEXT NOT NULL,      -- tool_exec | user_correction | provider_error | self_heal
  tool        TEXT,
  success     INTEGER,            -- 1/0 for tool_exec
  error_kind  TEXT,               -- timeout | denied | not_found | rate_limit | provider_5xx | ...
  message     TEXT,
  run_id      TEXT,
  thread_id   TEXT,
  created_at  TEXT NOT NULL
);
CREATE INDEX idx_feedback_kind_time ON feedback_events(kind, created_at);
CREATE TABLE feedback_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

**Writers:** `phoenix-agent` records every tool outcome (success/failure/error_kind) — it already builds a `ToolOutcome` with `decision` and `is_error`, so this is nearly free. A `user_correction` detector (§F-24b) records corrections. A `provider_error` writer hooks `phoenix_models`' `UsageRecord.error_kind` (already populated!).

**Reader:** `crates/phoenix-evolution` gains a `FeedbackSource` trait so the evolution engine can consume the ledger as a *dataset source* alongside `synthetic` and `golden`:
```rust
// crates/phoenix-evolution/src/dataset.rs
pub enum DatasetSource { Synthetic, Golden, FeedbackLedger }
```
**CLI:** `phoenix feedback list|stats|analyze`.
**API:** `GET /api/feedback`, `GET /api/feedback/stats`.

**Acceptance:** after a tool failure the ledger contains exactly one `tool_exec` row with `success=0` and a non-empty `error_kind`; `phoenix feedback stats --since 7d` reports tool failure rate, user-correction count, provider-error count; the evolution engine can build an `EvalDataset` from the ledger.

---

#### F-24 — Self-heal detectors

All five run in `phoenix-agent`'s `run_loop` before/after the model call, and all write a `self_heal` row to the feedback ledger.

| ID | Detector | OpenCrabs source | Phoenix design |
|---|---|---|---|
| F-24a | **Phantom tool call** — the model claims it called a tool it did not call | `phantom.rs` + `phantom_lang/{en,es,fr,id,pt,ru}.toml` | New `crates/phoenix-agent/src/selfheal/phantom.rs`. Multi-language pattern packs (6 TOML files) detect false completion claims. On first detection: inject a correction message and retry the turn. On second: fail the turn. |
| F-25 | **Gaslighting preamble** — leading paragraphs that disclaim capability | `gaslighting.rs` | `selfheal/gaslighting.rs` — strip leading paragraphs matching refusal patterns before the answer is persisted. |
| F-26 | **Text repetition** — output repeats itself | `repetition.rs` | Wire the existing `phoenix_pipeline::LoopDetectionHook` into the agent, OR implement natively: detect n-gram repetition ratio > 0.6 over the streamed delta → cancel the stream and retry once. |
| F-27 | **Tool loop** — same tool+args 4–8× | `tool_repeat.rs` | Same: wire `LoopDetectionHook`, break after N repeats. Phoenix already has `repetition_key(tool, &Value)`. |
| F-28 | **XML tool-call recovery** — provider emits `<tool_call>{...}</tool_call>` instead of a structured call | `bare_tool_call_extractor.rs` | `selfheal/xml_recovery.rs` — parse the XML block, synthesize a `ToolCall`, execute it. Handles 4 common shapes: bare, fenced, attribute-wrapped, nested `<name>/<args>`. |
| F-29 | **Rotation continuation** — provider rotated mid-stream; the agent must continue | provider `rotation` | `selfheal/rotation.rs` — when the router swaps providers mid-turn, inject a continuation prompt: "Continue the previous response from where it stopped." |

**Wiring plan (F-26/F-27 concretely):** `phoenix-agent`'s `run_loop` currently has no hook pipeline. Add:
```rust
// crates/phoenix-agent/src/selfheal/mod.rs
pub trait SelfHealDetector: Send + Sync {
    fn name(&self) -> &'static str;
    fn inspect(&self, ctx: &SelfHealContext) -> Option<SelfHealAction>;
}
pub enum SelfHealAction {
    Retry { reason: String, inject: Option<String> },
    Strip { reason: String },
    Break { reason: String },
    RecoverToolCall { call: ToolCall },
}
```
Run the detector chain on each assistant message before it is persisted. Each action is recorded in the feedback ledger with `kind='self_heal'`.

**Acceptance:** a scripted provider response containing `<tool_call>{"name":"fs_read","arguments":{"path":"x"}}</tool_call>` is recovered into an executed `fs_read` call; a response that claims "I have completed the task" with no tool call triggers exactly one retry and one `self_heal` ledger row; a tool called with identical args 5× breaks the loop and returns a `break` reason.

---

#### F-30 — Emergency compaction on prompt-too-long

**Source:** OpenCrabs `agent/service/compaction.rs` (soft 65% / hard 90% / emergency pre-truncate to 85%).
**Gap:** Phoenix has `compaction_threshold` (default 120 turns) + `compaction_keep_recent` — a *turn-count* trigger, not a *token-percentage* trigger.

**Design:** add to `phoenix-core::Budget` a `context_window` and to `phoenix-agent` a percentage-based trigger:
- 65% soft → background LLM compaction (Phoenix already has `summarize_for_compaction`).
- 90% hard → synchronous compaction before the next request.
- Provider returns 400 `context_length_exceeded` → **emergency**: pre-truncate to 85%, then soft-compact, then retry once.
This makes Phoenix's compaction scale with the model's actual window instead of a fixed turn count — required once `context_window` is per-provider (F-56).

**Acceptance:** with `context_window=1000` and a fake provider, the 65% and 90% triggers fire at the right turn; a `context_length_exceeded` error triggers exactly one emergency compaction + retry.

---

#### F-31 — Sticky fallback + swap event

**Source:** `src/brain/provider/fallback.rs` (sticky promotion) + `SwapEvent`.
**Gap:** Phoenix has a **single-hop** fallback list (`ModelDescriptor.fallbacks` → one alternate).
**Design:** make the fallback a **chain**: `fallbacks = ["a", "b", "c"]`, walked in order; on success, the working provider is **sticky** for the rest of the run (avoid re-walking a broken provider every turn); emit `PhoenixEvent::ModelFallback` (a new `EventKind` variant) so the TUI/web can show "switched provider".

---

#### F-32 — Decision cache (L1 exact-decision reuse)

**Source:** `src/decisions/{mod,normalize,report}.rs` + `db/repository/decision_cache.rs` + `db/repository/decision_stats.rs`; tool `decide_cached`.
**Design:** new crate `crates/phoenix-decisions`.
```rust
pub struct DecisionKey { pub canonical_hash: [u8;32], pub model_id: String, pub prompt_digest: String }
pub enum DecisionMode { Off, Shadow, Live }
pub struct DecisionCache { /* sqlite-backed L1 ring */ }
impl DecisionCache {
    pub fn lookup(&self, key: &DecisionKey) -> Option<CachedDecision>;
    pub fn store(&self, key: &DecisionKey, decision: &CachedDecision);
    pub fn stats(&self) -> DecisionStats;   // hits, misses, saved_tokens, saved_cost
}
```
**Modes:** `off` (disabled) / `shadow` (compute + record, never serve) / `live` (serve from cache). `shadow` is the safe default — it produces the accounting data before you trust reuse.

**Integration:** the agent's deterministic tool-only turns (e.g. `fs_read` of an unchanged file, `capability list`) can be cached. Cache only **deterministic, side-effect-free** tool calls; never cache model free-text (a cached answer may be stale for a mutable question).

**CLI:** `phoenix decisions stats|clear|report`.
**Acceptance:** in `shadow` mode, a repeated identical tool call produces a `shadow_hit` stat and the tool still executes; in `live` mode the second call is served from cache and reports `saved_tokens>0`; the cache never serves a non-deterministic tool.

---

#### F-33 — Epistemic engine (belief tracking)

**Source:** `src/brain/tools/epistemic.rs`
**Gap:** Phoenix's `MemoryItem` has `confidence` and `salience` but **no decay, no contradiction detection, no verify, no belief-level source attribution**.

**Design:** new crate `crates/phoenix-epistemic` (or a `beliefs` module in `phoenix-memory`).
```rust
pub enum Confidence { Contradicted, Uncertain, Inferred, Verified }   // same ordering as OpenCrabs
pub struct Belief { pub key: String, pub value: String, pub confidence: Confidence,
                    pub origin: String, pub recorded_at: DateTime<Utc>, pub last_verified: DateTime<Utc>,
                    pub hits: u64, pub last_used: Option<DateTime<Utc>>, pub notes: Option<String> }
pub struct EpistemicStore { pub beliefs: HashMap<String, Belief> }
impl EpistemicStore {
    pub fn add_belief(&mut self, key: &str, value: &str, conf: Confidence, origin: &str) -> ContradictionResult;
    pub fn verify_belief(&mut self, key: &str) -> bool;
    pub fn touch_belief(&mut self, key: &str) -> bool;
    pub fn apply_decay(&mut self, decay_days: i64) -> Vec<String>;
    pub fn delete_cold_beliefs(&mut self, max_age_days: i64) -> Vec<String>;
    pub fn backfill_from_content(&mut self, content: &str) -> usize;
}
```
**Decay rule (exact):** `Verified` is immune. `Inferred → Uncertain → Contradicted`. The clock is `last_used.unwrap_or(recorded_at)` — a recently *used* belief does not decay even if never re-verified.
**Contradiction:** a new value for an existing key archives the old belief under `contradicted:{ts}:{key}` (prefix, not suffix — a suffix would keep matching prefix queries forever) and returns `ContradictionResult::Contradicted{old_value,new_value}`.
**Storage:** a `beliefs` table in the main Phoenix DB (better than a TOML file — it needs to be queryable and owner-scoped).

**Integration with Phoenix memory:** `MemoryItem.kind` maps onto belief confidence; a `memory_write` with `confidence=verified` creates/updates a belief. `phoenix-memory`'s `consolidate()` (F-43) promotes repeated `inferred` beliefs to `verified` and decays stale ones — this finally gives `consolidate()` real work.

**Acceptance:** adding a belief with a conflicting value archives the old one and returns `Contradicted`; `apply_decay(30)` on a 31-day-old `inferred` belief returns it as `uncertain`; a `verified` belief survives `apply_decay`; `delete_cold_beliefs(90)` removes a 0-hit 91-day-old belief and keeps a 3-hit one.

---

#### F-34 — RSI agent (on top of Phoenix's evolution engine)

**Source:** `src/brain/rsi*.rs` (9 files), `src/brain/rsi_subsystem.rs`, `rsi_disposition.rs`, `rsi_proposals.rs`, `rsi_sync.rs`, `rsi_pruned.rs`, `rsi_skill_sequences.rs`, `rsi_stale_ledger.rs`, `rsi_stale_scan.rs`.
**Design decision — port the *signal*, not the *autonomy*:** OpenCrabs' RSI edits brain files **with no human approval**. Phoenix's `phoenix-evolution` requires explicit `approve` before `promote` and keeps a rollback-able version history. **Keep Phoenix's gate.**

What to port:
1. **Opportunity detection** from the feedback ledger (F-23):
   - tool failure rate > 40% over 7 days → opportunity
   - ≥ 3 user corrections → opportunity
   - ≥ 3 provider errors → opportunity
   - high-frequency bash patterns > 15/day → opportunity
2. **Routing taxonomy** — a change is routed to the right brain file by issue type (hard rules → `AGENTS.md`, tone → `SOUL.md`, tool patterns → `TOOLS.md`, knowledge → `MEMORY.md`, …). This is the `> Owns:` map, made executable.
3. **Proposal queue** — brain-file/skill/command/tool changes land as **proposals** requiring approval. Phoenix already has `skill_proposals`, `pending_memory_proposals`, `bot_profile_proposals` tables and a `Mission Control`-equivalent review surface in the web UI. Add `brain_proposals`.
4. **Daily cycle** — hourly cycle, SHA-256 dedup against the previous cycle (skip if identical), startup digest injected into the system prompt.
5. **Skills sequence analysis** (`rsi_skill_sequences`) — detect which skill sequences lead to success vs. failure. Phoenix's evolution engine can use this to build its `EvalDataset`.

**New table:**
```sql
CREATE TABLE brain_proposals (
  id TEXT PRIMARY KEY, owner_id TEXT, target_kind TEXT NOT NULL,  -- brain_file | skill | command | tool
  target_name TEXT NOT NULL, diff TEXT NOT NULL, rationale TEXT NOT NULL,
  evidence_refs TEXT NOT NULL,     -- JSON array of feedback_event ids
  confidence REAL NOT NULL, status TEXT NOT NULL,  -- pending | approved | rejected | applied
  created_at TEXT NOT NULL, decided_at TEXT, decided_by TEXT
);
```

**Acceptance:** 4 tool failures of the same tool within 7 days produce exactly one opportunity (deduped); a proposal is created against the correct brain file by taxonomy; a proposal cannot be applied without an explicit approval; applying it creates a backup and is revertible.

---

### 4.4 WORKSTREAM D — Channels (Phase 3)

> **Why:** This is the largest single gap and the largest single win. Phoenix has **no** way to talk to a user outside a browser tab. OpenCrabs has 6 channel adapters with 182 files of hard-won edge-case handling (dedup, edit-in-place, retry, rate limits, session gating, per-channel sessions).

#### F-01 — Channel Manager core

**Source:** `src/channels/{manager,factory,session_init,session_resolve,respond_to_scope,single_flight,transport_ready,owner_alert,target_resolver,background_work,bg_resume,commands,greeting,group_history,model_menu,question_common,typing_tick}.rs` (17 non-provider files)

**Design:** new crate `crates/phoenix-channels`.

```rust
pub trait ChannelAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    async fn health(&self) -> ChannelHealth;
    async fn deliver(&self, target: &ChannelTarget, msg: &OutboundMessage) -> Result<DeliveryReceipt, ChannelError>;
    fn allowed(&self, principal: &Principal) -> bool;
}

pub struct ChannelManager {
    adapters: HashMap<String, Arc<dyn ChannelAdapter>>,
    bindings: HashMap<ChannelTarget, ThreadId>,   // target -> Phoenix thread
    outbox: Outbox,
    governor: RateGovernor,                        // per-channel rate limiting
}

pub struct ChannelTarget { pub channel: String, pub chat_id: String, pub thread_id: Option<String> }
pub enum OutboundMessage { Text(String), Markdown(String), Rich(RichDoc), File{path:String,caption:Option<String>}, Image{path:String}, Voice{path:String}, Actions{buttons:Vec<Button>} }
```

**Core behaviors (from OpenCrabs):**
- **Session binding:** an incoming message from `channel:chat_id` maps to a Phoenix **thread**; the mapping is persisted, so the conversation continues across restarts.
- **Allowlist:** per-channel `allowed_users` / `allowed_chats`; a message from a non-allowed principal is **dropped silently** (never acknowledged).
- **`respond_to` filter:** `all` | `dm_only` | `mention` | `auto` — global and per-chat.
- **Ownership:** a channel principal maps to a Phoenix `Principal` (`phoenix-identity`), so channel traffic obeys the same RBAC as HTTP. **This is a Phoenix-specific improvement over OpenCrabs** and must not be lost.
- **Outbox + dedup:** every outbound message gets an idempotency key (`run_id` + `seq`); a retry after a timeout does not double-send.
- **Rate governor:** per-channel token bucket; excess is queued, not dropped.
- **Single-flight:** one active turn per session; a second message while a turn is running is queued and injected after the turn (this maps exactly onto Phoenix's existing `queued_messages` table).
- **Background work:** a channel turn may spawn a background task; on completion the result is pushed back to the channel.
- **Transport readiness:** a channel that is not yet connected does not accept messages; the manager drops them with a clear reason.

**New tables:**
```sql
CREATE TABLE channel_bindings (
  channel TEXT NOT NULL, chat_id TEXT NOT NULL, thread_id TEXT NOT NULL,
  owner_id TEXT, principal_id TEXT, label TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
  PRIMARY KEY (channel, chat_id)
);
CREATE TABLE channel_messages (
  id TEXT PRIMARY KEY, channel TEXT NOT NULL, chat_id TEXT NOT NULL, direction TEXT NOT NULL,
  thread_id TEXT, run_id TEXT, message_id TEXT, body TEXT, media_kind TEXT, media_ref TEXT,
  status TEXT NOT NULL,          -- queued | sent | delivered | failed
  error TEXT, idempotency_key TEXT, created_at TEXT NOT NULL, sent_at TEXT
);
CREATE TABLE channel_outbox (
  id TEXT PRIMARY KEY, channel TEXT NOT NULL, chat_id TEXT NOT NULL, payload TEXT NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0, next_attempt_at TEXT, status TEXT NOT NULL, created_at TEXT NOT NULL
);
```

**API:**
```
GET  /api/channels                    — configured channels + health
GET  /api/channels/{id}/health
GET  /api/channels/bindings
POST /api/channels/bindings           — bind a chat to a thread
POST /api/channels/{id}/send          — send a message (owner-scoped)
GET  /api/channels/messages
```

**Config:**
```toml
[channels.telegram]
enabled = true
bot_token = "env:TELEGRAM_BOT_TOKEN"
allowed_users = [123456789]
allowed_chats = []
respond_to = "mention"                # all | dm_only | mention | auto
groups = { "12345" = { respond_to = "all", allowed_users = [] } }
```

**Acceptance:** a message from an allowed user in an allowed chat creates a thread, runs a turn, and delivers the reply; a message from a disallowed user produces **no** thread, **no** run, and **no** reply; a second message during an active turn is queued and delivered after; a delivery failure retries with backoff and eventually lands in `channel_outbox` with `status='failed'` and a visible error.

---

#### F-02 — Telegram adapter

**Source:** `src/channels/telegram/` (48 files) — the most complete adapter. Key files: `handler`, `send`, `delivery`, `stream_loop`, `intermediates`, `progress`, `markdown`, `rich/{mod,parse,ast,detect,render_html,render_json,table,list,inline,mermaid,api,edit_dedup,rich_decode}`, `flow`, `flow_chrome`, `plan_card`, `keyboards`, `ephemeral`, `guest`, `group_name`, `member_events`, `menu_auto`, `menu_refresh`, `menu_scope`, `outbound_dedup`, `picker_limits`, `session_gate`, `session_resolve`, `state`, `titles`, `typing`, `userbot/*` (MTProto, experimental).

**Scope for Phoenix (v1):**
- Bot API long polling; webhook mode optional.
- Private chats: 1:1 with the owner.
- Groups: per-chat sessions; `respond_to` filter; bot mentions.
- Media in: photo, document, audio, voice, video, sticker.
- Media out: photo, document, voice (OGG/Opus), video.
- Message editing in place for streaming (edit the message as the turn progresses) with `edit_dedup` (don't re-edit with identical text) and rate-limit handling.
- Markdown/HTML rendering, with the **rich-message** renderer (tables, headings, task lists, code fences) ported from `telegram/rich/`.
- Keyboard buttons for approvals (`approve` / `deny`), inline keyboards, and poll fallback when options exceed the button cap.
- Slash command registration (`setMyCommands`) projected from the F-17 command catalog.
- Typing indicators, ephemeral messages, proactive sends.

**Acceptance:** a `/start` in DM creates a thread and replies; a group message without a mention is ignored when `respond_to='mention'`; a long reply is edited in place at most N times/second (rate-limited); a table in the reply renders as a real Telegram rich table when `rich_messages=true` and as an aligned monospace grid when false; an approval request arrives as two buttons and the answer resumes the parked run.

---

#### F-03 — Discord adapter

**Source:** `src/channels/discord/` (34 files) — `tool_card`, `tool_group`, `tool_card_store`, `plan_card`, `interactions`, `pending_interactions`, `reactions`, `suggest_options`, `table_convert`, `trace_answer`, `tracked_turn`, `typing`, `governor`, `options_host`, `cowork`, `poll`, `resume`, `sessions`, `state`.

**Scope:** gateway connection; tool calls rendered as **one grouped message per turn** with an Expand/Collapse button and live editing; slash commands registered per guild; select menus and modal forms; native Discord markdown tables; thread auto-creation for tool turns; reaction-as-turn (approval emoji = continue, stop emoji = pause).

**Acceptance:** a turn with 6 tool calls produces one message, not six; the Expand button reveals per-call detail; a reaction on the bot message creates a new turn.

---

#### F-04 — Slack adapter

**Source:** `src/channels/slack/` (21 files) — Socket Mode, Block Kit, `external upload` flow (`files.getUploadURLExternal` + `completeUploadExternal`), `flow_progress`, `followups`, `table_convert`, `reactions`, `tool_group`.

**Scope:** Socket Mode app; per-channel sessions; Block Kit tool cards; native file upload with correct MIME types; `chat:write`, `channels:history`, `files:read/write`, `reactions:write`, `app_mentions:read` scopes documented in `phoenix.toml.example`.

---

#### F-05 — WhatsApp / F-06 Trello / F-07 Signal+Google Chat

**Scope (v2, later phases):** WhatsApp needs QR pairing, MTProto-ish store handling, native voice notes, and blocklists — it is by far the heaviest adapter (39 files upstream). Trello is tool-only (22 actions) and cheap. Signal/Google Chat are thin.

**Explicit recommendation:** ship **Telegram first** (best ROI: free, no business verification for basic use, richest OpenCrabs implementation to port), then **Discord**, then **Slack**, then **a generic webhook channel** (F-08) which unlocks user-built integrations cheaply, and only then WhatsApp.

---

#### F-08 — Generic webhook channel

**Design:** `POST /api/channels/webhook/{channel_id}` accepting a signed JSON payload, mapping it to a turn, and delivering the reply to a configured URL. This is the cheapest way to add "any channel" before writing per-provider adapters, and it generalizes the existing `POST /api/webhooks/github`.

---

### 4.5 WORKSTREAM E — Multimodal (Phase 4)

| ID | Feature | Phoenix design | Deps |
|---|---|---|---|
| F-46 | **Voice STT** | New crate `crates/phoenix-voice`. `SpeechToText` trait with impls: `OpenAiCompatibleStt` (`/v1/audio/transcriptions`), `GroqStt`, `VoiceboxStt` (2 s liveness probe before each request), `LocalWhisperStt` (whisper.cpp via `whisper-rs`; Tiny 75 MB / Base 142 MB / Small 466 MB / Medium 1.5 GB). One entry point; `[providers.stt] fallback_chain` provides auto-failover (e.g. local → Groq → OpenAI). | `whisper-rs` (optional feature), `reqwest` |
| F-47 | **Voice TTS** | Same crate. `TextToSpeech` trait: `OpenAiTts` (`/v1/audio/speech`), `OpenAiCompatibleTts`, `VoiceboxTts` (async `/generate` → poll `/generate/{id}/status` → fetch), `LocalPiperTts` (Python venv). All outputs normalized to **OGG/Opus** via `ensure_opus` before delivery so every channel gets a consistent format. | `reqwest`, optional `piper` |
| F-48 | **Fallback chains** | `[providers.stt] fallback_chain = ["local_whisper", "groq"]`, `[providers.tts] fallback_chain = [...]`. A dead engine fails fast to the next. | — |
| F-49 | **Browser automation** | New crate `crates/phoenix-browser`. CDP over WebSocket to a Chromium-based browser. 9 verbs: `navigate`, `click`, `type`, `eval`, `content`, `screenshot`, `wait`, `find`, `close` + `shadow` DOM support. Auto-detect Chromium binaries; **never** Firefox. Browser process is started under the OS sandbox with a temp profile, and network egress is constrained to the CDP port. | `tokio-tungstenite`, `headless_chrome` (optional) |
| F-50 | **Web scrape** | `crates/phoenix-browser` or `phoenix-tools::web_scrape`. `fetch` → `clean` (boilerplate strip) → `extract` (main content) → `to_markdown` → `export`. Plus `sitemap` discovery. SSRF-checked via the existing `EgressPolicy`. | `scraper`/`readability` |
| F-51 | **Document parsing** | New crate `crates/phoenix-documents`. `parse_document(path)` → text for PDF (`pdf-extract`), DOC (`rwml`), DOCX (`quick-xml` streaming), XLSX/XLSM/XLSB/XLS/ODS (`calamine` — all five Excel variants + ODS), CSV (`csv`), HTML, TXT, MD, JSON, XML. Spreadsheets → readable tables with sheet headers. Legacy binary `.ppt` is explicitly **out of scope** (by design). | `pdf-extract`, `calamine`, `quick-xml`, `csv`, `rwml` |
| F-52 | **Document generation** | `generate_document(format, spec)` → XLSX (live Excel formulas), DOCX, PDF natively; PPTX via `python-pptx` when present. Per-format styling: brand colors, page headers/footers with logo + page numbers, zebra tables, frozen headers, autofilters, number formats, PowerPoint brand templates. Image blocks embed PNG/JPEG inline (optional caption in PDF/DOCX). | `rust_xlsxwriter`, `docx-rs`, `printpdf` |
| F-53 | **Video analysis** | `analyze_video` → Gemini multimodal (`inline` ≤ 18 MB; resumable Files API for larger). Non-Gemini providers get a frame-extraction fallback (ffmpeg → `analyze_image` per frame) — a roadmap item upstream; port the Gemini path now, the fallback later. | `reqwest`, `ffmpeg` (optional) |
| F-54 | **PDF → page images** | `pdf_to_images` via `poppler` (`pdftoppm`). Enables vision models to read scanned PDFs. `phoenix doctor` detects poppler and reports it as a capability. | `poppler` (system dep) |

**Config:**
```toml
[providers.stt]
engine = "local_whisper"              # local_whisper | groq | openai_compatible | voicebox
fallback_chain = ["groq", "openai_compatible"]
[providers.stt.openai_compatible]
base_url = "https://api.groq.com/openai/v1"
model = "whisper-large-v3-turbo"

[providers.tts]
engine = "openai"
voice = "alloy"
fallback_chain = ["local_piper"]

[image.vision]
enabled = true
model = "gemini-3.1-flash-image-preview"
provider = "openrouter"
[image.generation]
enabled = true
model = "gemini-2.5-flash-image"

[browser]
enabled = false
binary = ""                            # auto-detect
headless = true
timeout_ms = 30000
sandboxed = true
```

**Acceptance:** (1) a voice note on Telegram is transcribed and answered; (2) with the local engine down, the STT chain falls through to Groq and the run still succeeds; (3) TTS output is byte-identical OGG/Opus regardless of backend; (4) `browser_navigate` to a local test page returns the DOM content and a PNG screenshot; (5) `parse_document` on an `.xlsx` returns the sheet name, headers, and rows; (6) `generate_document` produces a valid `.xlsx` whose formula cell re-evaluates in Excel; (7) `pdf_to_images` on a scanned PDF produces one PNG per page.

---

### 4.6 WORKSTREAM F — Memory & Code Intelligence (Phase 5)

> **Why:** Phoenix's memory is the weakest part of an otherwise strong system. `consolidate()` is a stub; embeddings are computed per query and thrown away; there is no FTS5; `code_index` is a regex heuristic with no call graph. OpenCrabs' published eval numbers (precision@2 0.625 → 0.917, memory injected 89.5% → 17.4%) show exactly how much is on the table.

| ID | Feature | Design | Acceptance |
|---|---|---|---|
| F-36 | **FTS5 keyword index** | Add an FTS5 virtual table `memory_fts(content, tokens='unicode61', content='memory_items')` maintained by triggers on `memory_items`. FTS5 is bundled in `rusqlite` (feature `bundled`) — no new dependency. | `memory_search("invoice")` ranks rows that only match on a token the current keyword scorer misses; FTS index stays in sync after insert/update/delete. |
| F-37 | **Vector index** | `sqlite-vec` (Rust extension, `rusqlite` loadable extension) or a `f32` BLOB table + in-process HNSW. Prefer **`sqlite-vec`** — a single file, no server, works with the existing `bundled` SQLite. Persist embeddings; never recompute per query. | The same query twice issues **zero** embedding API calls on the second run; a vector-only hit (no shared keywords) is returned in the top-k. |
| F-38 | **RRF hybrid fusion** | `score = Σ 1/(k + rank_i)` over FTS5 rank and vector rank, `k=60`. Replace the current "keyword multi-term + optional cosine rerank on top-8". | On the 12-positive/12-negative fixture corpus, precision@2 ≥ 0.90 and false-positive rate ≤ 0.30 (OpenCrabs' published targets). |
| F-39 | **Chunking** | Split documents > N bytes into overlapping chunks (e.g. 1,200 bytes / 200 overlap); index and embed **per chunk**, not per document average. | A 300 KB document is retrievable at chunk granularity; no empty-placeholder vectors (OpenCrabs found 25.5% of its vectors were empty placeholders). |
| F-40 | **Index freshness** | Refresh on **write** (index immediately) *and* on **search** (detect a stale digest and re-index). OpenCrabs cut worst-case staleness from 15 h to "current". | Edit a memory file, search within 1 s → the new content is returned without a restart. |
| F-41 | **Daily logs** | `$PHOENIX_HOME/memory/YYYY-MM-DD.md` — an auto-written summary per day of every turn. Gives Phoenix a human-readable daily trace that survives DB compaction. | After a turn, the day's log contains the turn summary; the log rotates at midnight; the log is retrievable by `memory_search`. |
| F-42 | **Embedding modes** | `[memory] embedding_mode = "local" \| "api" \| "fts_only"`. Local = `embeddinggemma-300M` (768-dim, offline) via `candle`/`ort`; API = any OpenAI-compatible `/v1/embeddings`; FTS-only = no embeddings (VPS-friendly, ~0 RAM). **Auto-detect VPS** (no `/proc` + low RAM + container markers) and default to `fts_only`. | In `fts_only` mode, zero embedding calls and no embedding dependency is loaded; in `api` mode, a failure degrades to `fts_only` rather than erroring the turn. |
| F-43 | **Real consolidation** | Replace the stub `consolidate()`: (1) dedupe near-identical memories; (2) merge related `semantic` items; (3) promote `episodic` → `semantic` after N recalls; (4) expire `working` items; (5) decay epistemic beliefs (F-33). | `consolidate()` returns a non-zero count on a seeded corpus; running it twice is idempotent; a promoted belief is retrievable with higher salience. |
| F-44 | **Code graph** | New crate `crates/phoenix-codegraph` using **tree-sitter** (Rust, TS/JS, Python, Go grammars). Extracts symbols (fn/struct/enum/trait/impl/class/interface/type/const/module), **call edges** (caller→callee, file:line), and imports. Replaces the regex heuristic in `phoenix-tools::code_index`. Port OpenCrabs' four extractor fixes: receiver-qualified callee normalization, enum-variant noise filtering (`Some`/`Ok`/`Err`/`None`), test-name de-ranking, and nested-call/impl recursion. | "Who calls `foo`?" returns exact callers with file:line; "find duplicate implementations" finds 3/3; a 1,900-file repo indexes in < 30 s. |
| F-45 | **Recall benchmark harness** | `crates/phoenix-eval` (or extend `benchmarks/`) — a fixture-scored recall/precision harness (12 positive + 12 negative queries) plus a 6-language variant (en/ru/es/pt/fr/id) and a live-corpus check. Reports precision@2, recall@2, FPR, and "% of memory injected". | `cargo bench -p phoenix-eval --bench memory` prints the table; a regression below threshold fails CI. |
| F-80 | **Security eval harness** | Docker-based prompt-injection suite (`attacks.jsonl`) run against the agent + tools. | A documented attack corpus produces a pass/fail report; the `security-audit` skill and `phoenix-security` policies are exercised. |

**Config:**
```toml
[memory]
embedding_mode = "api"                # local | api | fts_only
embedding_provider = "openai-compatible"
embedding_model = "text-embedding-3-small"
vector_dim = 1536
retrieval_limit = 6
rrf_k = 60
chunk_bytes = 1200
chunk_overlap = 200
daily_logs = true
```

---

### 4.7 WORKSTREAM G — Provider Breadth (Phase 6)

| ID | Feature | Design | Acceptance |
|---|---|---|---|
| F-55 | **Prompt caching** ⭐ | Phoenix sends the stable prefix (system prompt + brain files + earlier turns) on every request and pays full price. Anthropic supports native `cache_control: ephemeral` markers + the caching beta header. OpenAI/OpenRouter cache server-side (OpenRouter needs `cache_enabled=true`, default on). Qwen/Alibaba is zero-config by endpoint/model detection. Add `cache_enabled` to `ProviderConfig` and `cache_ttl` (default 300 s, range 1–86400). Track `cached_input_tokens` (already in `phoenix_core::Usage`!) and surface the **cache efficiency** in `/api/usage` (F-65). | With `cache_enabled=true` on Anthropic, a second identical-prefix request reports `cached_input_tokens > 0`; a test asserts the `cache_control` marker appears in the serialized request body. |
| F-56 | **Per-provider `context_window`** | Move `context_window` from `ModelConfig` to `ProviderConfig` (keep the model-level value as a fallback). Default 200,000. Combined with F-30, compaction triggers at 65%/90% **of the effective window**. | A provider with `context_window=1000000` does not compact at the 200k default; a model-level override still applies when the provider sets none. |
| F-57 | **Per-provider vision/generation pinning** | `ProviderConfig.vision_model` and `ProviderConfig.generation_model`. `analyze_image` calls the vision model **on the same provider endpoint** (no second API key). `[providers.fallback] vision = [...]` / `generation = [...]` pin the route. | A provider with `vision_model` set can analyze images with only its own key; `generate_image` routes to the pinned provider before falling back to the global Gemini section. |
| F-58 | **Per-provider timeouts** | `timeout_secs` caps a non-streaming request; `stream_idle_timeout_secs` caps **inter-chunk silence** only (never caps a healthy long stream). Defaults: 3600 s CLI/local, 120 s OpenAI-compatible remote, 20 s native Anthropic/Gemini. | A stream that produces a chunk every 5 s for 10 minutes is not killed by `timeout_secs=60`; a stream that goes silent for `stream_idle_timeout_secs` is dropped and retried. |
| F-59 | **Gemini streaming** | `stream_gemini` for `streamGenerateContent?alt=sse`. Phoenix currently returns an explicit error so callers fall back to non-streaming — a real UX gap. | A Gemini turn streams deltas through `AgentStreamEvent::TextDelta`; the existing non-streaming path still works. |
| F-60 | **CLI providers** | `ClaudeCliProvider`, `OpenCodeCliProvider`, `CodexCliProvider`, `QwenCodeCliProvider` — spawn the CLI, speak its stream format, parse the assistant text. | A configured CLI provider completes a turn and its output appears in the transcript; a missing binary fails with a clear "not installed" message, not a panic. |
| F-61 | **OAuth + account rotation** | Qwen OAuth with **multi-account rotation**: on 429, rotate to the next account; each account has a `TokenManager` with background refresh and a persisted slot. | With 2 accounts, a 429 on account 0 transparently succeeds on account 1; a refresh keeps the token alive. |
| F-62 | **Live model discovery** | `GET /v1/models` from the provider, merged into the curated table. Custom providers: paste-by-default for API keys, Enter-to-load live models, typed-not-in-list models accepted and merged. | `phoenix models list` shows live models when the provider is reachable and the curated table offline; a typed model id is accepted even if absent from the list. |
| F-63 | **Provider matrix expansion** | Add native adapters: **GitHub Copilot** (uses the Copilot subscription), **OpenRouter** (400+ models), **MiniMax**, **Xiaomi MiMo** (server-side caching), **z.ai GLM** (General + Coding API), **Moonshot Kimi** (API + Coding plan). Most are OpenAI-compatible, so the work is config + quirks (endpoints, reasoning-content field, plan auth). | Each provider passes a 1-turn smoke test through the shared adapter test harness; `phoenix doctor` reports provider reachability. |
| F-64 | **Session provider/model persistence** | Each session remembers its provider + model and restores it on switch. Phoenix's `ModelConfig` is global; a per-thread model override is needed. | Switching a thread's model persists; returning to the thread restores the model. |

---

### 4.8 WORKSTREAM H — Ops, UX & Governance (Phase 7)

| ID | Feature | Design | Acceptance |
|---|---|---|---|
| F-65 | **Usage dashboard** | `/api/usage` exists but has no dashboard. Add: daily activity charts; cost breakdown by **project / provider / model / activity**; a cache-efficiency column; period filters (Today/Week/Month/All); **session auto-categorization** (Development, Bug Fixes, Features, Refactoring, Testing, Documentation, CI/Deploy). The `usage_records` table already has provider/model/run_id/latency/usage — the gap is aggregation + categorization. | `phoenix usage --period week` prints a per-model table with a `% cache` column; sessions are auto-categorized; historical sessions show `~$X.XX` estimates. |
| F-66 | **Config hot-reload** | A file watcher on `phoenix.toml` + `keys.toml`; on save, re-`load_with_options` and apply: provider swap, tool re-registration, context budget, commands, skills, brain files. The TUI *and* the daemon both pick it up on the next message. | Saving a changed `context_window` affects the next turn without a restart; an invalid file is rejected and the previous config is retained with a clear error. |
| F-67 | **NL config editing** | A `config_manager` tool: `read` / `write` / `set` (dotted path) / `reload` / `validate` / `provider` / `key`. Writes go through `phoenix-config`'s `apply_override` and re-serialize. | "set my context window to 1M" results in `context_window = 1000000` in the file; a `reload` forces a re-read when the watcher missed a change. |
| F-68 | **Onboarding wizard** | A TUI wizard: provider keys → model selection → channel pairing (QR for WhatsApp) → voice setup → skill/command setup → setup-gap report. Phoenix has `phoenix setup` (scripted) and `phoenix doctor` (diagnostic); the wizard is the interactive front door. | A first-time user completes setup in the TUI without editing TOML by hand; `setup_gaps` lists what is still missing. |
| F-69 | **TUI parity** | Priority order: (1) **mission control** — an in-TUI review inbox for proposals (Phoenix has the web equivalent); (2) **profiles & skills dialogs**; (3) **theme packs** (~30 `.toml` themes, user themes dir, `theme_picker`); (4) **mouse support**; (5) **clipboard routing**; (6) **background session switcher**; (7) **plan overlay**; (8) **help catalog**; (9) **split panes**. | Each item is independently shippable; the TUI gains a `phoenix tui --theme` flag and a user-theme directory. |
| F-70 | **Self-update** | `evolve` tool + `phoenix upgrade`: `release_check` (GitHub releases), `via_binary_download`, `via_cargo_install`, `verify` (checksum/signature), `archive` (keep the old binary), `restart_status` (report whether a restart is pending), `binary_health`. | `phoenix upgrade --check` reports the latest version; `--apply` downloads, verifies, swaps, and reports that a restart is required; a failed verification leaves the current binary untouched. |
| F-71 | **Service install + watchdog** | `phoenix service install` → systemd unit / launchd plist / Windows Scheduled Task; a watchdog timer restarts a wedged daemon; `phoenix daemon` headless mode (serve without a TUI). | On Linux, `systemctl --user start phoenix` runs the daemon; the watchdog restarts it after a forced kill. |
| F-72 | **`doctor --fix`** | Extend `phoenix doctor` with `--fix`: repair stuck cron rows, clear stale plan markers, fix loose file permissions, re-validate config, rebuild a stale memory index, reconcile orphaned side effects. | `phoenix doctor --fix` on a seeded broken state exits 0 and reports each repair; `--fix` never performs a destructive repair without `--yes`. |
| F-73 | **Secret `zeroize`** | Phoenix's `phoenix_security::Secret` should zero its bytes on drop. `phoenix-security` has a `Redactor` — extend it to guarantee `[REDACTED]` in every debug/log path, including `Debug` impls. | A dropped secret's memory is zeroed (unit test with a `Drop` observer); `format!("{:?}", secret)` never contains the value. |
| F-74 | **Approval policy modes** | Add `[agent] approval_policy = "ask" \| "auto_session" \| "auto_always"`. `ask` = current behavior; `auto_session` = approve once per session per command shape (Phoenix already has `ApprovalStore::record_session_grant`); `auto_always` = auto-approve within policy limits, still blocked by execpolicy `forbidden` rules and `denied_tools`. | `auto_session` grants persist for the thread only and are not persisted to disk; `forbidden` execpolicy rules still win in every mode. |
| F-75 | **Safety gates** | `$PHOENIX_HOME/safety/*.toml` — declarative gates (e.g. "never write outside the workspace", "never run `rm -rf`", "never touch prod DB") evaluated **before** execpolicy, with a distinct denial reason. | A gate violation denies the call with a `safety_gate` reason distinct from an execpolicy denial, and the audit event records which gate fired. |
| F-76 | **Isolated profile workspaces** | Phoenix profiles layer *config*; OpenCrabs profiles isolate the *workspace*. Add `[profiles.NAME] workspace_root` + `PHOENIX_HOME/profiles/NAME/` for brain, memory, sessions, and skills. | `phoenix -p work` uses a separate brain, memory DB, and session set; no state leaks between profiles. |
| F-77 | **Sources footer** | When a turn calls any search engine, append a bounded **Sources** footer harvested from that turn's tool output, even if the model cited nothing. | A turn that used `web_search` always ends with a Sources section listing up to N URLs; a turn that used no search tool has no footer. |
| F-78 | **Hash-verified edits** | `hashline_edit` — an edit that carries the content hash the model read; if the file changed since, the edit is refused. Phoenix's `apply_patch` currently applies without a freshness check. | A patch whose file changed after the model read it is refused with a clear "file changed since read" error, unless `expected_sha256` matches. |

---

## 5. Implementation Roadmap

### Phase 0 — Foundation (1 week)

| # | Item |
|---|---|
| 0.1 | Create the branch `feature/opencrabs-parity` from `main` |
| 0.2 | Add `crates/phoenix-cron`, `crates/phoenix-brain` (empty, with Cargo.toml + lib skeleton) to the workspace |
| 0.3 | Add the config sections `[scheduler]`, `[brain]`, `[channels]`, `[providers.stt]`, `[providers.tts]`, `[browser]`, `[memory].embedding_mode` — all `#[serde(default)]` so existing `phoenix.toml` files keep working |
| 0.4 | Extend `phoenix-core::EventKind` with the new events: `ModelFallback`, `SelfHeal`, `CronFired`, `ChannelMessage`, `CacheHit`, `BrainProposal` |
| 0.5 | Add `docs/FEATURE_PARITY_MATRIX.md` rows for every new F-ID; keep the existing rule: *"Never promote `IN_PROGRESS` to `VERIFIED` without source-based acceptance evidence."* |
| 0.6 | Extend `phoenix-cli::features` to report each new capability's effective state (enabled / available / unavailable + the controlling key) |

### Phase 1 — Autonomy Foundation (4 weeks) — *highest ROI*

| Sprint | Deliverable | F-IDs |
|---|---|---|
| 1.1 | Cron parser + tests (DST, macros, ranges) | F-09 |
| 1.2 | Cron store, scheduler loop, `cron_manage` tool, API, CLI | F-10, F-11, F-12 |
| 1.3 | Brain files: discovery, core/contextual split, `load_brain_file`, seeding, prompt assembly | F-13, F-14, F-15 |
| 1.4 | Command catalog + `commands.toml` + TUI `/` autocomplete | F-17 |
| 1.5 | Lazy tool tiering + `tool_search` + name-only inventory | F-20 |

**Phase 1 exit criteria:** a cron job fires unattended and produces a visible turn; `SOUL.md` changes take effect without a restart; a request sends ≤ 25 tool schemas.

### Phase 2 — Self-Healing & Learning (5 weeks)

| Sprint | Deliverable | F-IDs |
|---|---|---|
| 2.1 | Feedback ledger (separate `feedback.db`) + writers + CLI/API | F-23 |
| 2.2 | Self-heal detector framework + phantom (6 languages) + gaslighting | F-24, F-25 |
| 2.3 | Repetition + tool-loop wiring (activate `phoenix-pipeline` hooks), XML recovery, rotation continuation | F-26, F-27, F-28, F-29 |
| 2.4 | Percentage-based compaction + emergency compaction + sticky fallback | F-30, F-31 |
| 2.5 | Decision cache (shadow mode default) + stats | F-32 |
| 2.6 | Epistemic engine + belief store + memory integration | F-33 |
| 2.7 | RSI opportunity detection + proposal queue + taxonomy routing (still approval-gated) | F-34 |
| 2.8 | Dynamic tools (`tools.toml`) + tool-name self-heal + hash-verified edits | F-19, F-21, F-78 |

### Phase 3 — Channels (7 weeks)

| Sprint | Deliverable | F-IDs |
|---|---|---|
| 3.1 | Channel Manager core, bindings, outbox, governor, single-flight, API, config | F-01 |
| 3.2 | Telegram v1 (DMs, groups, media, edit-in-place, markdown, allowlists) | F-02 |
| 3.3 | Telegram v2 (rich messages, keyboards, polls, slash-command registration, plans) | F-02, F-18 |
| 3.4 | Generic webhook channel | F-08 |
| 3.5 | Discord (tool cards, slash commands, components, reactions) | F-03 |
| 3.6 | Slack (Socket Mode, Block Kit, file upload) | F-04 |
| 3.7 | Signal / Google Chat (thin adapters) | F-07 |

### Phase 4 — Multimodal (6 weeks)

| Sprint | Deliverable | F-IDs |
|---|---|---|
| 4.1 | `phoenix-voice`: STT engines + fallback chain | F-46, F-48 |
| 4.2 | `phoenix-voice`: TTS engines + OGG/Opus normalization | F-47, F-48 |
| 4.3 | `phoenix-browser`: CDP client + 9 verbs | F-49 |
| 4.4 | Web scrape / extract / markdown export | F-50 |
| 4.5 | `phoenix-documents`: parsing (13 formats) | F-51 |
| 4.6 | `phoenix-documents`: generation (XLSX/DOCX/PDF/PPTX) | F-52 |
| 4.7 | Video analysis + PDF→images | F-53, F-54 |

### Phase 5 — Memory & Code Intelligence (6 weeks)

| Sprint | Deliverable | F-IDs |
|---|---|---|
| 5.1 | FTS5 index + RRF hybrid fusion (replacing the current rerank) | F-36, F-38 |
| 5.2 | Vector index (`sqlite-vec`) + persisted embeddings + modes | F-37, F-42 |
| 5.3 | Chunking + freshness + daily logs | F-39, F-40, F-41 |
| 5.4 | Real consolidation + epistemic integration | F-43 |
| 5.5 | `phoenix-codegraph` (tree-sitter) replacing the regex `code_index` | F-44 |
| 5.6 | Recall benchmark harness + security eval harness | F-45, F-80 |

### Phase 6 — Providers (5 weeks)

| Sprint | Deliverable | F-IDs |
|---|---|---|
| 6.1 | Prompt caching (Anthropic native + OpenAI/OpenRouter + Qwen) + cache-efficiency accounting | F-55 |
| 6.2 | Per-provider `context_window`, timeouts, vision/generation pinning | F-56, F-57, F-58 |
| 6.3 | Gemini streaming | F-59 |
| 6.4 | CLI providers (Claude / OpenCode / Codex / Qwen Code) | F-60 |
| 6.5 | OAuth + account rotation; live model discovery | F-61, F-62 |
| 6.6 | Provider matrix expansion (Copilot, OpenRouter, MiniMax, MiMo, GLM, Kimi) + session model persistence | F-63, F-64 |

### Phase 7 — Ops & UX (5 weeks)

| Sprint | Deliverable | F-IDs |
|---|---|---|
| 7.1 | Usage dashboard + categorization + cache efficiency | F-65 |
| 7.2 | Config hot-reload + NL config tool | F-66, F-67 |
| 7.3 | Onboarding wizard | F-68 |
| 7.4 | TUI mission control + dialogs + theme packs | F-69 |
| 7.5 | Self-update + service install + watchdog + `doctor --fix` | F-70, F-71, F-72 |
| 7.6 | Secret `zeroize` + approval policy modes + safety gates + profile isolation + sources footer | F-73..F-77 |

### 5.1 Effort summary

| Phase | Weeks | New LOC (est.) | Test LOC (est.) | New crates |
|---|---|---|---|---|
| 0 | 1 | 400 | 100 | 2 |
| 1 | 4 | 3,600 | 1,400 | 1 (`phoenix-brain`) |
| 2 | 5 | 5,200 | 2,100 | 1 (`phoenix-decisions`) + 1 (`phoenix-epistemic`) |
| 3 | 7 | 9,800 | 2,900 | 1 (`phoenix-channels`) |
| 4 | 6 | 7,400 | 2,200 | 2 (`phoenix-voice`, `phoenix-browser`, +`phoenix-documents`) |
| 5 | 6 | 6,900 | 2,600 | 1 (`phoenix-codegraph`) |
| 6 | 5 | 6,100 | 1,800 | 0 |
| 7 | 5 | 5,300 | 1,600 | 0 |
| **Total** | **39** | **~44,700** | **~14,700** | **9** |

> Adjust for the fact that ~30% of Phase 2 is *wiring existing `phoenix-pipeline` hooks* rather than new code, and Phase 5 replaces ~600 LOC of regex `code_index` rather than adding to it. **Net new: ~38,000 LOC Rust + ~14,700 LOC tests.**

---

## 6. Architecture Deltas

```
                              ┌──────────────────────────────────────┐
                              │        phoenix-channels (NEW)        │
                              │  Manager │ Telegram │ Discord │      │
                              │  Slack   │ Webhook  │ Outbox  │      │
                              └───────────────┬──────────────────────┘
                                              │ ChannelAdapter trait
   ┌──────────────┐   ┌──────────────┐       │
   │ phoenix-cron │   │ phoenix-voice│       │
   │ (NEW)        │   │ (NEW)        │       │
   │ parser+loop  │   │ STT/TTS      │       │
   └──────┬───────┘   └──────────────┘       │
          │                                   │
          ▼                                   ▼
┌────────────────────────────────────────────────────────────────┐
│                        phoenix-agent                            │
│   run_loop ──► SelfHealDetector chain (NEW)                   │
│      │           phantom │ gaslight │ repetition │ loop │ XML  │
│      │           rotation │ emergency-compaction               │
│      ▼                                                        │
│   ToolRegistry ──► lazy tiering (NEW) ──► tool_search          │
│      │                                                        │
│      ▼                                                        │
│   phoenix-brain (NEW)   phoenix-decisions (NEW)                │
│   SOUL/USER/AGENTS/...  L1 decision ring                      │
│      │                                                        │
│      ▼                                                        │
│   phoenix-epistemic (NEW) ──► phoenix-memory                    │
│   beliefs/confidence        FTS5 + vec + RRF (NEW)             │
│                                  │                             │
│                                  ▼                             │
│                            phoenix-codegraph (NEW)             │
└────────────────────────────────────────────────────────────────┘
        │                    │                    │
        ▼                    ▼                    ▼
  phoenix-models      phoenix-evolution      phoenix-storage
  (+caching, Gemini,   (+FeedbackLedger       (+28 migrations)
   CLI/OAuth,         dataset source,
   context_window)    RSI opportunities)
```

**Dependency rule (preserve Phoenix's acyclic graph — ADR-002/ADR-003):**
- `phoenix-core` gains **no** new dependencies.
- `phoenix-brain` depends only on `phoenix-core` + `serde` + `regex`.
- `phoenix-cron` depends on `phoenix-core` + `chrono` + `chrono-tz` + `cron`.
- `phoenix-channels` depends on `phoenix-core` + `phoenix-identity` + `phoenix-storage` + `reqwest` — **not** on `phoenix-agent` (avoid a cycle: the agent is *driven by* channels, not the reverse).
- `phoenix-voice`, `phoenix-browser`, `phoenix-documents` are leaf crates depending on `phoenix-core` + `reqwest`.
- `phoenix-decisions`, `phoenix-epistemic`, `phoenix-codegraph` are leaf crates.
- `phoenix-agent` gains `phoenix-brain`, `phoenix-cron` (read-only), `phoenix-decisions`, `phoenix-epistemic`.
- `phoenix-api` gains `phoenix-channels`, `phoenix-cron`, `phoenix-voice`.

---

## 7. Config Schema Additions (consolidated)

```toml
# ── Scheduler ───────────────────────────────────────────────────
[scheduler]
enabled = false
tick_seconds = 30
timezone = "UTC"
max_concurrent_jobs = 4
run_timeout_secs = 3600
catch_up = false

# ── Brain / directives ──────────────────────────────────────────
[brain]
enabled = true
root = "brain"
core_files = ["SOUL.md", "USER.md", "AGENTS.md"]
contextual_files = ["CODE.md", "TOOLS.md", "SECURITY.md", "MEMORY.md", "BOOT.md", "HEARTBEAT.md"]
preamble = "default"
max_bytes_per_file = 32768
index_only_contextual = true

# ── Commands ────────────────────────────────────────────────────
[commands]
enabled = true
path = "commands.toml"
# built-ins are always available; this adds user-defined ones

# ── Channels ────────────────────────────────────────────────────
[channels.telegram]
enabled = false
bot_token = "env:TELEGRAM_BOT_TOKEN"
allowed_users = []
allowed_chats = []
respond_to = "mention"
rich_messages = true
inline_markdown_documents = false

[channels.discord]
enabled = false
bot_token = "env:DISCORD_BOT_TOKEN"
allowed_users = []
allowed_channel_ids = []
respond_to = "mention"

[channels.slack]
enabled = false
bot_token = "env:SLACK_BOT_TOKEN"
app_token = "env:SLACK_APP_TOKEN"
allowed_users = []
allowed_channel_ids = []

[channels.webhook]
enabled = false
secret = "env:PHOENIX_WEBHOOK_SECRET"
target_url = ""

# ── Voice ────────────────────────────────────────────────────────
[providers.stt]
engine = "local_whisper"
fallback_chain = ["groq", "openai_compatible"]
[providers.stt.groq]
api_key = "env:GROQ_API_KEY"
model = "whisper-large-v3-turbo"
[providers.stt.openai_compatible]
base_url = ""
model = ""
[providers.stt.local_whisper]
model = "base"

[providers.tts]
engine = "openai"
voice = "alloy"
fallback_chain = ["local_piper"]
[providers.tts.openai]
api_key = "env:OPENAI_API_KEY"
model = "gpt-4o-mini-tts"
[providers.tts.local_piper]
profile = "ryan"

# ── Browser ─────────────────────────────────────────────────────
[browser]
enabled = false
binary = ""
headless = true
timeout_ms = 30000
sandboxed = true
allowed_hosts = []

# ── Memory (extended) ───────────────────────────────────────────
[memory]
embedding_mode = "fts_only"       # local | api | fts_only
vector_dim = 0
rrf_k = 60
chunk_bytes = 1200
chunk_overlap = 200
daily_logs = false

# ── Tool tiering ────────────────────────────────────────────────
[tools]
lazy_tools = false
core_tools = []                    # empty = use the built-in core set
tool_search_max_results = 5

# ── Governance (extended) ───────────────────────────────────────
[agent]
approval_policy = "ask"           # ask | auto_session | auto_always

[safety]
dir = "safety"
```

**Backward compatibility:** every new key has a default; `Config::validate()` gains checks for the new invariants (cron expression validity at load, `embedding_mode` × `vector_dim` consistency, channel token presence, `core_files` ∩ `contextual_files` = ∅).

---

## 8. Database Migration Plan

New migrations, numbered from the current head (`0027`):

| ID | File | Contents |
|---|---|---|
| `0028` | `cron_jobs.sql` | `cron_jobs`, `cron_job_runs` |
| `0029` | `brain.sql` | `brain_files`, `brain_proposals`, `brain_backups` |
| `0030` | `channels.sql` | `channel_bindings`, `channel_messages`, `channel_outbox`, `channel_principals` |
| `0031` | `feedback.sql` | *(separate `feedback.db`; not in the main migration set)* |
| `0032` | `decisions.sql` | `decision_cache`, `decision_stats` |
| `0033` | `epistemic.sql` | `beliefs`, `belief_contradictions` |
| `0034` | `memory_search.sql` | `memory_fts` (FTS5), `memory_chunks`, `memory_vectors` |
| `0035` | `codegraph.sql` | `code_symbols`, `code_call_edges`, `code_imports`, `code_files` |
| `0036` | `voice.sql` | `voice_transcripts`, `voice_syntheses` |
| `0037` | `usage.sql` | `usage_categories`, `usage_periods` |
| `0038` | `browser.sql` | `browser_sessions`, `browser_artifacts` |
| `0039` | `documents.sql` | `document_artifacts` |

**Migration rules (existing Phoenix practice):**
- Every migration is idempotent (`IF NOT EXISTS`).
- `schema_migrations` tracks applied versions.
- **A known gap in Phoenix's roadmap:** "migration runner with checksums" is unchecked. Add checksum verification in Phase 0 — a changed already-applied migration must fail loudly, not silently diverge. This is a prerequisite for shipping 11 new migrations.
- `feedback.db` is a **separate SQLite file** (matching OpenCrabs) so ledger corruption cannot take down the main store. It gets its own tiny migration set.

---

## 9. API Surface Additions (consolidated)

```
# Scheduler
GET    /api/cron/jobs                     POST   /api/cron/jobs
GET    /api/cron/jobs/{id}                PATCH  /api/cron/jobs/{id}
DELETE /api/cron/jobs/{id}                POST   /api/cron/jobs/{id}/run
GET    /api/cron/jobs/{id}/runs           GET    /api/cron/status

# Brain
GET    /api/brain/files                   GET    /api/brain/files/{name}
PUT    /api/brain/files/{name}            GET    /api/brain/proposals
POST   /api/brain/proposals/{id}/approve  POST  /api/brain/proposals/{id}/reject
GET    /api/brain/backups                 POST   /api/brain/seed

# Commands
GET    /api/commands                      POST   /api/commands
GET    /api/commands/{name}               PATCH  /api/commands/{name}
DELETE /api/commands/{name}               POST   /api/commands/reload

# Channels
GET    /api/channels                      GET    /api/channels/{id}/health
GET    /api/channels/bindings             POST   /api/channels/bindings
DELETE /api/channels/bindings/{channel}/{chat_id}
POST   /api/channels/{id}/send            GET    /api/channels/messages
POST   /api/channels/webhook/{channel_id}

# Feedback / decisions / epistemic
GET    /api/feedback                      GET    /api/feedback/stats
POST   /api/feedback                      GET    /api/decisions/stats
DELETE /api/decisions                     GET    /api/epistemic/beliefs
POST   /api/epistemic/beliefs             POST   /api/epistemic/beliefs/{key}/verify
POST   /api/epistemic/decay               GET    /api/epistemic/contradictions

# Memory / code graph
GET    /api/memory/search                 POST   /api/memory/consolidate
GET    /api/memory/daily/{date}           GET    /api/codegraph/symbols
GET    /api/codegraph/callers/{symbol}   GET    /api/codegraph/callees/{symbol}
POST   /api/codegraph/reindex

# Voice / browser / documents
POST   /api/voice/transcribe              POST   /api/voice/synthesize
POST   /api/browser/open                  POST   /api/browser/{id}/navigate
POST   /api/browser/{id}/click            POST   /api/browser/{id}/type
GET    /api/browser/{id}/content          GET    /api/browser/{id}/screenshot
POST   /api/browser/{id}/close            POST   /api/documents/parse
POST   /api/documents/generate

# Usage
GET    /api/usage/dashboard?period=week   GET    /api/usage/categories
```

**All routes are owner-scoped** (ADR-005) and role-checked. Channel routes additionally check the channel's allowlist.

---

## 10. CLI Additions (consolidated)

```
phoenix cron        list|show|create|update|delete|enable|disable|run|status
phoenix brain       list|show|edit|seed|backups|proposals|approve|reject
phoenix commands    list|add|remove|show|reload
phoenix channels    list|health|bindings|bind|send|doctor
phoenix feedback    list|stats|analyze|clear
phoenix decisions   stats|clear|report
phoenix epistemic   list|beliefs|verify|decay|contradictions
phoenix memory      consolidate|search|daily|backfill|doctor
phoenix codegraph   index|reindex|symbols|callers|callees|stats
phoenix voice       transcribe|synthesize|voices|test
phoenix browser     open|navigate|click|type|content|screenshot|close
phoenix documents   parse|generate
phoenix usage       [--period today|week|month|all]
phoenix upgrade     --check|--apply|--rollback
phoenix service     install|uninstall|status
phoenix daemon      (headless server, no TUI)
phoenix doctor      --fix
```

---

## 11. Test Strategy

### 11.1 Per-feature requirements

Every F-ID must ship with:
1. **Unit tests** for the pure logic (parser, ranking, normalization, confidence decay).
2. **Integration tests** against the real SQLite store (in a temp DB), not mocks.
3. **A contract test** for anything crossing a crate boundary.
4. **A CLI smoke test** for every new command.
5. **An HTTP route test** for every new route, including the **unauthorized** and **wrong-owner** cases (Phoenix's existing pattern in `crates/phoenix-api/tests/`).

### 11.2 Specific high-value test suites

| Suite | What it proves | Target |
|---|---|---|
| `cron_dst` | 5-field parsing, DOW mapping, macro rejection, DST spring/fall correctness | 100% branch |
| `brain_prompt_order` | The assembled prompt has `AGENTS.md` last, `SOUL.md` before it, contextual files **not** inlined, index present | exact-order assertion |
| `tool_tiering` | ≤ 25 schemas on a cold request; `tool_search` activates; inventory names are real tools; headless roster excludes interactive tools | 100% of catalog.rs |
| `selfheal_phantom` | 6 language packs each detect their phantom pattern; the 2nd detection fails the turn | per-language |
| `memory_recall` | precision@2 ≥ 0.90, recall@2 ≥ 0.90, FPR ≤ 0.30 on the 12+/12− fixture; 6-language variant | numeric threshold |
| `memory_freshness` | Edit → searchable within 1 s, no restart | 1 s bound |
| `codegraph_callers` | Exact callers with file:line; 3/3 duplicate implementations; 4 extractor-regression cases | port OpenCrabs' 4 |
| `epistemic_decay` | Verified immune; decay chain; contradiction archive; cold-fact deletion | 100% |
| `channel_allowlist` | Disallowed user ⇒ no thread, no run, no reply | 100% |
| `channel_singleflight` | A second message during a turn is queued and delivered after | 100% |
| `prompt_caching` | `cache_control` marker present; `cached_input_tokens > 0` on a repeat | 100% |
| `voice_fallback` | Local down → Groq → OpenAI chain; OGG/Opus output is byte-consistent | 100% |
| `migration_checksums` | A modified applied migration fails loudly | 100% |

### 11.3 CI gates

- `cargo build --workspace` — no warnings in new crates.
- `cargo test --workspace` — all green; new suites are **not** `#[ignore]`d.
- `cargo clippy --workspace -- -D warnings` for the new crates.
- A **contract test** that every name in `EXTENDED_TOOL_INVENTORY` resolves to a registered tool (ported from OpenCrabs' `tool_inventory_names_are_extended_not_core`).
- A **parity ledger test** that reads `docs/FEATURE_PARITY_MATRIX.md` and fails if an F-ID marked `VERIFIED` has no linked test file.

---

## 12. Risks & Mitigations

| # | Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|---|
| R-1 | **Scope explosion.** 80 features is 6+ months of work; the value may not land. | High | High | Phase 1 (4 weeks) delivers cron + brain + tool tiering — 60% of the *perceived* gap for 10% of the effort. Ship Phase 1 first, then re-evaluate. |
| R-2 | **Regressing Phoenix's governance.** OpenCrabs' autonomy model (unapproved brain edits, `auto-always` approvals) is *weaker* than Phoenix's. A sloppy port would weaken a differentiator. | Medium | **Critical** | Explicit policy in the plan: Phoenix keeps the approval gate, the promotion gate, and the holdout split. Only F-34's *signal* is ported, not its autonomy. Add a "governance regression" test: no path may write a brain file, promote a skill, or widen a permission without an approval record. |
| R-3 | **Tool-schema token regression.** Lazy tiering could break models that expect a tool to exist. | Medium | Medium | Ship `lazy_tools` **off by default**, flip it on after the `tool_search` UX is proven. Keep the name-only inventory so the model never claims a capability is missing. |
| R-4 | **Channel credential sprawl.** 6 adapters × 2 credentials each. | High | Medium | One `[channels.*]` block per adapter, all secrets via `env:`/`file:`/`phoenix-auth:`. `phoenix doctor` checks presence and reachability without printing secrets. |
| R-5 | **Telegram/Discord API churn.** Bot API and Gateway versions change; rich-message support is recent. | High | Medium | Pin the API surface in an adapter-level contract test with recorded fixtures; feature-detect rich messages and fall back to HTML. |
| R-6 | **Voice/Whisper model size.** 466 MB (Small) / 1.5 GB (Medium) downloads. | Medium | Medium | Ship `Tiny` (75 MB) and `Base` (142 MB) first; `Medium` is opt-in with a download-time warning. Never auto-download. |
| R-7 | **Browser/CDP security.** A browser is a full-privilege surface. | Medium | **Critical** | Browser runs under the OS sandbox with a temp profile, no ambient credentials, network egress limited to the CDP port, `allowed_hosts` allowlist, and a hard timeout. `browser_eval` is `RiskLevel::Privileged` and requires approval. |
| R-8 | **`sqlite-vec` availability.** A loadable extension may not be present or may not build on all targets. | Medium | Medium | Abstract behind a `VectorStore` trait: `sqlite-vec` (preferred) \| `f32`-BLOB + brute-force (fallback, fine below ~50k chunks) \| disabled (→ FTS-only). No hard dependency. |
| R-9 | **Migration drift.** 11 new migrations + Phoenix's unchecked "checksums" item. | Medium | **High** | Add migration checksums in Phase 0 **before** any new migration lands. |
| R-10 | **Feedback-ledger privacy.** The ledger records user corrections and tool outputs. | Medium | High | `feedback.db` is a separate file; retention is capped (default 30 days); content is redacted through the existing `Redactor` before write; the ledger is never included in a model prompt without the same untrusted-data framing the memory context already uses. |
| R-11 | **RSI runaway.** Automated proposals could flood the review queue. | Medium | Medium | Opportunity detection is rate-limited (max 3 proposals/day), deduped by SHA-256, and the promotion gate is unchanged. An explicit `phoenix brain proposals --reject-all` bulk action. |
| R-12 | **Code-graph build cost.** tree-sitter grammars for 5 languages add compile time and binary size. | Medium | Low | Feature-gate behind `code-graph` (mirroring OpenCrabs' own `#[cfg(feature = "code-graph")]`), default **on** for Rust only, optional for the rest. |
| R-13 | **Upstream drift.** OpenCrabs is a fast-moving 2,000-file repo. | High | Low | This plan pins to a specific upstream state; re-audit before each phase. Track upstream deltas monthly; do not chase every upstream commit. |
| R-14 | **Two competing config surfaces.** `phoenix.toml` + `brain/` + `commands.toml` + `tools.toml` + `safety/`. | High | Medium | A single `phoenix.toml` remains the **only** place Phoenix's own settings live. Brain/commands/tools/safety live under `$PHOENIX_HOME` and are documented as *agent-owned directive files*, exactly like OpenCrabs' separation. `phoenix doctor` lists every file and its owner. |

---

## 13. Deliberate Exclusions — what NOT to port

| OpenCrabs feature | Why excluded |
|---|---|
| **Autonomous brain-file editing without approval** (`self_improve` applies changes directly) | Phoenix's approval-gated model is strictly safer and is a differentiator. Port the *feedback signal* (F-23) and the *taxonomy* (F-34), keep the gate. |
| **Telegram Userbot (MTProto)** | Experimental upstream, receive-only, high risk. Defer indefinitely. |
| **WhatsApp as a personal-assistant primary channel** | Heavy (39 upstream files, pairing, store protocol, blocklists, newsletters). Schedule for v2 only after Telegram/Discord/Slack are proven. |
| **`/dev` slash command** | Upstream-specific; Phoenix has its own CLI surface. |
| **Theme packs (30 `.toml` themes)** | Low value; F-69 ships a theme *catalog* mechanism, not the packs. |
| **VBA module tool** | Excel-macro-specific; near-zero Phoenix relevance. |
| **Daily-log-as-file for long-term memory** | Phoenix's SQLite memory is stronger; F-41 ships daily logs as a *human-readable trace*, not as the memory store. |
| **OpenCrabs' `auto-always` approval as a default** | Ship it as an explicit opt-in mode (F-74) with loud warnings, never a default. |
| **A separate `feedback.db` *instead of* Phoenix's main store** | Kept separate (matches upstream, protects the main store), but add a `--in-memory`/ephemeral mode for tests and a documented retention policy. |

---

## 14. Acceptance Criteria for the Whole Programme

The port is **complete** when:

1. **Every F-ID in §3** is either `IMPLEMENTED` with a linked test, or explicitly `EXCLUDED` with a written rationale in `docs/FEATURE_PARITY_MATRIX.md`.
2. `docs/FEATURE_PARITY_MATRIX.md` moves the "Desktop, channel bridges, installer" row from `NOT_STARTED` to `VERIFIED` with source-based evidence.
3. `contracts/alpha-parity.md` (959 route rows, currently 412 covered / 547 pending) gains the new routes; the pending count drops.
4. A **fresh install on a clean machine** can: `phoenix setup` → configure a provider → `phoenix tui` → chat → `/crontab`-style schedule a job → receive the result over Telegram → approve a tool call from a Telegram button → resume the run → audit the run in `/api/runs/{id}/events`.
5. `cargo test --workspace` is green; `cargo bench -p phoenix-eval --bench memory` reports precision@2 ≥ 0.90.
6. **No governance regression:** a test asserts that no brain file, skill, permission, or execpolicy rule can change without an approval record.
7. Zero telemetry: no outbound traffic except LLM calls, web search, channel delivery, and explicitly-configured dynamic tools.

---

## Appendix A — OpenCrabs source map (for porting reference)

| Phoenix target | OpenCrabs source |
|---|---|
| `phoenix-cron` | `src/cron/{mod,schedule_util,scheduler,pipeline,trigger,send_scope}.rs` |
| `phoenix-brain` (files) | `src/brain/prompt_builder.rs`, `src/brain/brain_sections.rs`, `src/brain/section_rank.rs`, `src/brain/filter.rs`, `src/brain/directives.rs`, `src/brain/brain_sections.rs` |
| `phoenix-brain` (skills) | `src/brain/skills.rs`, `src/brain/tools/seen_skills.rs`, `src/brain/tools/skill_gate.rs` |
| `phoenix-brain` (commands) | `src/brain/commands.rs`, `src/brain/tools/slash_command.rs`, `src/brain/tools/slash_onboard.rs` |
| `phoenix-brain` (safety) | `src/brain/tools/brain_file_safety.rs`, `src/brain/tools/brain_verify.rs` |
| `phoenix-tools::catalog` | `src/brain/tools/catalog.rs` |
| `phoenix-tools::dynamic` | `src/brain/tools/dynamic/{mod,loader,tool}.rs` |
| `phoenix-agent::selfheal` | `src/brain/agent/service/{phantom,gaslighting,repetition,tool_repeat,loop_break,fenced_command}.rs`, `src/brain/agent/service/phantom_lang/*.toml` |
| `phoenix-agent::rotation` | `src/brain/provider/{fallback,chain_order,cooldown,rate_limiter}.rs` |
| `phoenix-agent::compaction` | `src/brain/agent/service/{compaction,compaction_notice,compaction_prompts,compaction_stream,truncation}.rs` |
| `phoenix-evolution` (feedback) | `src/brain/{rsi,rsi_command_patterns,rsi_disposition,rsi_git_history,rsi_proposals,rsi_pruned,rsi_skill_sequences,rsi_stale_ledger,rsi_stale_scan,rsi_subsystem,rsi_sync}.rs`, `src/db/repository/feedback_ledger.rs` |
| `phoenix-decisions` | `src/decisions/{mod,normalize,report}.rs`, `src/db/repository/decision_{cache,stats}.rs`, `src/brain/tools/decide_cached.rs` |
| `phoenix-epistemic` | `src/brain/tools/epistemic.rs`, `src/brain/memory_recall.rs` |
| `phoenix-memory` (hybrid) | `src/memory/{index,search,chunk_fts,chunker,vector_search,embedding,embedding_config,freshness,backfill_sweep,external,external_sweep,shared_sessions,health_report,doctor}.rs` |
| `phoenix-codegraph` | `src/memory/symbol_extractor.rs` |
| `phoenix-channels` (core) | `src/channels/{manager,factory,session_init,session_resolve,respond_to_scope,single_flight,transport_ready,owner_alert,target_resolver,background_work,bg_resume,commands,greeting,group_history,model_menu,question_common,typing_tick}.rs` |
| `phoenix-channels::telegram` | `src/channels/telegram/` (48 files) |
| `phoenix-channels::discord` | `src/channels/discord/` (34 files) |
| `phoenix-channels::slack` | `src/channels/slack/` (21 files) |
| `phoenix-channels::whatsapp` | `src/channels/whatsapp/` (39 files) |
| `phoenix-channels::trello` | `src/channels/trello/` |
| `phoenix-voice` | `src/channels/voice/{service,local_tts,local_whisper,openai_stt,openai_tts,voicebox_stt,voicebox_tts,availability,text_cleanup,mod}.rs` |
| `phoenix-browser` | `src/brain/tools/browser/` (16 files) |
| `phoenix-tools::web_scrape` | `src/brain/tools/web_scrape/` (8 files) |
| `phoenix-documents` | `src/brain/tools/doc_gen/{mod,tool,docx,pdf,xlsx,pptx,input,schema,fonts/*}.rs`, `src/brain/tools/doc_parser.rs`, `src/brain/tools/pdf_to_images.rs` |
| `phoenix-models` (caching) | `src/brain/provider/{trait,types,factory,fallback}.rs` + provider-specific `cache_control` handling |
| `phoenix-models` (CLI providers) | `src/brain/provider/{claude_cli,opencode_cli,codex_cli,command_code_cli,codex_oauth}.rs` |
| `phoenix-models` (OAuth rotation) | `src/brain/provider/qwen.rs` |
| `phoenix-usage` | `src/usage/{cards,categorizer,dashboard,data,layout,pricing,mod}.rs` |
| `phoenix-config` (hot reload) | `src/brain/tools/toml_hot_reload.rs`, `src/config/{update,repair,health,guard,flock,winlock,startup_checks}.rs` |
| `phoenix-cli` (onboarding) | `src/tui/onboarding/` (24 files) |
| `phoenix-cli` (TUI) | `src/tui/` (150 files) — see `app/`, `render/`, `pane/`, `onboarding/`, `theme_catalog/` |
| `phoenix-cli` (self-update) | `src/brain/tools/evolve/` (12 files) |
| `phoenix-cli` (service) | `src/scripts/{install.sh,setup.sh,watchdog.sh,opencrabs-watchdog.service,opencrabs-watchdog.timer}` |
| `phoenix-eval` | `src/eval/{baseline,before_after,compaction,recall,replay,scorer,manifest,live,panel,produce,self_awareness}.rs` + `src/eval/security-eval/` |
| `phoenix-storage` (feedback) | `src/db/repository/feedback_ledger.rs`, `src/db/repository/{usage_ledger,tool_execution,pending_request,pending_followup,notify_queue,plan_card,recent_paths,session_skills,session_binding,background_task,analytics_event}.rs` |

## Appendix B — Phoenix commands that OpenCrabs does *not* have (keep these)

`phoenix exec` (Codex-shaped JSONL, `--output-schema`, `--worktree`, `--ephemeral`, `--ide-context`, `--add-dir`, `-c key=value` overrides) · `phoenix apply` · `phoenix app-server` (JSON-RPC for editors) · `phoenix mcp serve` (Phoenix as an MCP server) · `phoenix artifacts` (hash-linked lineage) · `phoenix effects` (side-effect journal) · `phoenix worktree` · `phoenix boards` · `phoenix auth` (PATs, Argon2id, session signing) · `phoenix sandbox` (3 OS backends) · `phoenix execpolicy` (Codex `.rules` DSL) · `phoenix evolution` (holdout promotion + rollback) · `phoenix checkpoint` (git shadow commits) · `phoenix features` (effective capability state) · `phoenix skills` (library, tiers, curator, pins) · `phoenix memory` (proposal queue) · `phoenix watch` (workspace changes) · `phoenix trace` · `phoenix queue` · `phoenix doctor` · `phoenix completion`.

**None of these are replaced by the port.** The plan is strictly additive.

---

*End of document. Next step: approve Phase 0 + Phase 1 scope and open `feature/opencrabs-parity`.*
