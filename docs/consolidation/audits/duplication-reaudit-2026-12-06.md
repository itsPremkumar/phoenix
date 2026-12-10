# Duplication re-audit after the 2026-12-06 consolidation

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06. READ-ONLY re-audit: no source edited, no cargo run, no tests run.
Baseline: `docs/consolidation/audits/frontend-duplication.md` (2026-12-05) and
`docs/consolidation/DUPLICATION-REGISTER.md` (DUP-01…DUP-44).
Tree: `735718c6` plus unrelated uncommitted changes (`Cargo.lock`,
`crates/platform/storage/phoenix-storage-live/src/live_hub.rs`, and two frontend
test-support files modified concurrently by another session while this audit ran).
None were touched; the test-loader counts were re-run after the concurrent change and
are unchanged (23 / 86 / 215).

## Method

All counts were produced from the working tree with throwaway Node/PowerShell scans
(outside the repo, in `%TEMP%\opencode\dupaudit`; same convention as the 2026-12-05
audit, which also kept its inventory scripts outside the repo). Each command below is
what was run; the Node scans are described precisely enough to re-create (regex,
normalization, threshold).

| Metric | Command | Scan definition |
|---|---|---|
| Frontend exported-name duplicates | `node scan-frontend-names.mjs frontend/src` | Walk `frontend/src/**/*.{ts,tsx}`, skip `index.ts(x)`; collect `export (function\|const\|class\|interface\|type\|enum) NAME`; a name counts when declared in ≥2 distinct files |
| Frontend exact function clusters | `node scan-frontend-fnclusters.mjs frontend/src` | Starts at `function NAME(` / `const NAME =`; brace-matches the body; strips comments; normalizes whitespace; body ≥6 lines; SHA-1 of normalized body; cluster = same hash in ≥2 distinct files |
| Rust exact fn clusters | `node scan-rust-fnclusters.mjs crates` | `fn NAME(` in `crates/**/*.rs`; brace-match with a Rust-aware lexer (nested block comments, strings, raw strings, char vs lifetime); comments stripped; whitespace collapsed; body ≥6 lines; cluster = same hash in ≥2 distinct files |
| Rust whole-file copies | `node scan-rust-identical-files.mjs crates` | SHA-256 per `.rs` file; groups with identical content |
| Config count literals | `(Select-String -Path config\models.toml -Pattern '^\[\[models\]\]').Count`; same for `providers.toml`; then `rg -n '\b8875\b\|\b8,875\b' config -g '*.toml' -g '*.json' -g '!catalogs/**'` and the same for `232` | Actual block counts vs count literals repeated in config files |
| Frontend helper clones | `rg -n "^\s*(export\s+)?(function\|const)\s+(failureText\|clampLimit\|assertReason\|asRecord\|optNum\|asString\|asBool)\b" frontend/src/lib` | Local definitions vs canonical definitions/imports |
| Test loader | `$files = Get-ChildItem frontend\tests -Recurse -Filter *.test.mjs -File; … (data:text/javascript) -and (transpileModule) -and -not (test-modules.mjs)` | Files containing a literal `data:text/javascript` URL **and** `transpileModule` **without** importing `tests/support/test-modules.mjs` |

## Before → after

| Metric | 2026-12-05 audit | 2026-12-06 re-audit | Δ | Comparable? |
|---|---|---|---|---|
| `frontend/src` files scanned | 333 | 353 | +20 | yes |
| Duplicate exported names (distinct files) | **92** (83×2, 9×≥3) | **91** (84×2, 7×≥3) | −1 | yes; same method, small regex differences |
| Duplicate type/interface names | **220** | 48 exported type names in ≥2 files; 303 if non-exported declarations are counted | not comparable | the 2026-12-05 method was not recorded; neither variant reproduces 220, so the number is not a usable gate |
| Exact duplicate function bodies | **26** clusters | **8** clusters | −18 | yes (approximate hashing both times) |
| Duplicate 6-line blocks | 232 | not re-measured | — | — |
| Duplicate endpoint literals | 67 | not re-measured | — | — |
| Test files | 204 | 215 | +11 | yes |
| Test files importing `test-modules.mjs` | 24 | 86 (text match) | +62 | partly: 86 includes any import from the helper |
| Test files with inline `data:`+`transpileModule` and no shared helper | 133 re-implemented / 24 examined-and-skipped remainder | **23** | −110 vs the original 133 | yes for the strict pattern |
| `failureText` definitions | 5 | 2 (canonical `http.ts:133` + local `sentinel.ts:436`) | −3 | yes |
| `clampLimit` definitions | 2 local + canonical | 3 (canonical `http.ts:150` + local `sentinel.ts:326`, `side-effects.ts:234`) | 0 | yes |
| `assertReason` definitions | 3 | 3 (canonical `http.ts:176` + local `completion.ts:1005`, `harness-lab.ts:852`) | 0 | yes |
| Rust exact fn clusters | no baseline | **262** clusters (2,300 files, 27,852 fns) | new metric | no baseline |
| Rust byte-identical files | no baseline | 3 groups / 9 files (5 of them empty placeholder files, 2 real copies) | new metric | no baseline |
| Model-count literal `8875` | 8,875 models | 5 occurrences / 4 files; actual `[[models]]` = 8,875 | consistent | yes |
| Provider-count literal `232` | header said 205 (DUP-11) | 3 occurrences / 3 files; header, spec and actual `[[providers]]` all 232 | fixed | yes |

Top frontend clusters remaining (all 2 files each): `Panel` 14 lines
(`RunInspectorSection.tsx:121` / `RunInspectorTimeline.tsx:78`), `capturingFetch`
14 (`bot-capabilities.ts:247` / `bot-model-config.ts:432`), `mentionSections` 13
(`Composer.tsx:753` / `MessagesSection.tsx:1608`), `Failed` 9
(`ProjectInspectorSection.tsx:198` / `ProjectOverviewPanel.tsx:81`), `formatUptime`
9 (`SystemMonitorSection.tsx:61` / `VitalsSection.tsx:82`), `tz`/`browserTimezone` 7
(`ScheduledSection.tsx:61` / `bot-routines.ts:227`), `section` 7
(`project-detail.ts:112` / `project-inspector.ts:90`), `ramTone`/`loadTone` 6
(`SystemMonitorSection.tsx:73` / `VitalsSection.tsx:112`).

## Top 15 remaining duplicate clusters (ranked by lines × files)

Rust dominates; the largest frontend cluster is 14 lines × 2 files (score 28).

| # | Cluster | Lines | Files | Score | Sites | Classification |
|---|---|---|---|---|---|---|
| 1 | `apply_goal_plan` | 230 | 2 | 460 | `hosts/phoenix-api/src/lib.rs:4499`, `hosts/phoenix-api-kernel/src/lib.rs:1049` | true duplicate — DUP-29 (F01) |
| 2 | `connect` | 132 | 2 | 264 | `phoenix-agent-terminal-ui/src/daemon_client.rs:278`, `phoenix-tui-daemon-client/src/daemon_client/mod.rs:278` | whole-file copy — N-01 |
| 3 | `connect_direct` | 117 | 2 | 234 | `phoenix-agent-terminal-ui/src/direct_transport.rs:146`, `phoenix-tui-daemon-client/src/direct_transport.rs:146` | whole-file copy — N-01 |
| 4 | `client_event_from_value` | 116 | 2 | 232 | `phoenix-agent-terminal-ui/src/daemon_client.rs:80`, `phoenix-tui-daemon-client/src/daemon_client/mod.rs:80` | whole-file copy — N-01 |
| 5 | `generate_goal_plan` | 91 | 2 | 182 | `hosts/phoenix-api/src/lib.rs:4365`, `hosts/phoenix-api-kernel/src/lib.rs:939` | true duplicate — DUP-29 (F01) |
| 6 | `replaced_link_eof_only_fails_its_own_pending_requests` (test) | 72 | 2 | 144 | `phoenix-agent-terminal-ui/src/direct_transport.rs:512`, `phoenix-tui-daemon-client/src/direct_transport.rs:512` | test copy — N-01 |
| 7 | `estimator_counts_text_thinking_tool_calls_and_images` | 67 | 2 | 134 | `phoenix-agent-ai/src/stream.rs:232`, `phoenix-ai-providers/src/stream.rs:336` | true duplicate within the old stack — DUP-13 |
| 8 | `new` (constructor variant A) | 6 | 21 | 126 | 21 `phoenix-storage-*-repos/src/repositories/*.rs` files (e.g. `mcp_task_repository.rs:67`, `assessment.rs:53`, `cron_repository.rs:95`) | boilerplate — N-03 |
| 9 | `build_params` | 63 | 2 | 126 | `phoenix-ai-providers/src/providers/google.rs:132`, `.../google_vertex.rs:191` | true duplicate within the old stack — DUP-17 |
| 10 | `stream_anthropic` / `stream_openai_responses` | 55 | 2 | 110 | `phoenix-ai-providers/src/providers/anthropic/stream.rs:116`, `.../openai_responses.rs:95` | true duplicate — DUP-17 |
| 11 | `rebuild` | 52 | 2 | 104 | `phoenix-agent-terminal-ui/src/keybindings.rs:394`, `phoenix-tui-keybindings/src/keybindings/mod.rs:394` | near-copy — N-01 |
| 12 | `spawn_mock_worker` | 46 | 2 | 92 | `phoenix-agent-terminal-ui/src/direct_transport.rs:403`, `phoenix-tui-daemon-client/src/direct_transport.rs:403` | whole-file copy — N-01 |
| 13 | `new` (constructor variant B) | 6 | 15 | 90 | 15 storage repo files (e.g. `agent_message_repository.rs:44`, `task_repository.rs:103`, `peer_repository.rs:323`) | boilerplate — N-03 |
| 14 | `read_peer_auth_response` | 45 | 2 | 90 | `phoenix-agent-terminal-ui/src/direct_transport.rs:268`, `phoenix-tui-daemon-client/src/direct_transport.rs:268` | whole-file copy — N-01 |
| 15 | `stringify_value` | 42 | 2 | 84 | `phoenix-agent-terminal-ui/src/keybindings.rs:277`, `phoenix-tui-keybindings/src/keybindings/mod.rs:277` | near-copy — N-01 |

## Resolved today (2026-12-06)

Register rows closed today (status now `resolved` in the register):

| Register item | Resolution | Commit |
|---|---|---|
| DUP-11 `providers.toml` header count 205 vs 232 | header, spec and actual `[[providers]]` blocks now all read 232 | `c65f10d2` |
| DUP-20 three cron parsers | `CronSchedule` is the only parser | `ff1abb46` |
| DUP-21 many tick/dispatch loops | one `decide()` dispatch policy | `d24d6233` |

Frontend sub-families closed today under DUP-34 (register section G):

| Sub-item | Resolution | Commit(s) |
|---|---|---|
| Popover/menu behaviour ×8 | `useFloatingMenu` in `lib/use-floating-menu.ts`, all 8 menus migrated | `33f7ca39` |
| Async state re-implemented per section | `useAsyncRead` (proof slice, remaining exact fits, retain-previous variant) | `9fb350a3`, `3c863719`, `f4db5e1e` |
| Inline `errMsg` bypass (exact-equivalence slice) | 6 sites in chat-shell/bots adopted `errMsg`; remainder classified intentional | `53b8dcb8` |
| Dead react-query layer | `lib/queries/memory.ts` + provider removed, `@tanstack/react-query` dropped | `9c9645b4`, `8a8a957f` |
| Test-loader batches 1–8 | 56 files on `tests/support/test-modules.mjs` (batches 1–5 and 6–8) plus stub injection and proof migrations | `99f26c75`, `8a930c95`, `8f2fdb60`, `66a329df`, `61ee5bb2`, `4e29b9e4`, `d773903c`, `e06cb873`, `73bb7a49`, `39fac50c` |
| Envelope helper clones | exact duplicates consolidated onto `lib/api-envelope.ts` | `78404e17` |
| `optNum`/`optStr`/`optBool` clones | exact duplicates consolidated | `c334f064` |
| Project DTO exact duplicates | identical project DTO types deduplicated | `2b5092d8` |

Also recorded today, outside the DUP rows: observability Task 1.1 correlation
(`001fe25d`), PowerShell Waves 0–4 (`2ab3792a` and the entrypoint moves), and the
single-sourced Rust toolchain pin (`ca598abb`).

**Resolved count: 3 register rows + 8 frontend sub-families** (DUP-11, DUP-20,
DUP-21; popover, async hook, errMsg slice, react-query, test loader, envelope
helpers, opt helpers, project DTOs).

## Still open

| Register item / finding | Re-audit evidence | Status |
|---|---|---|
| DUP-01, DUP-04…DUP-10 | not re-measured (config/model work) | unchanged |
| DUP-13 old/new provider stacks | clusters #7 and #9 above: `estimator_counts…` ×2 (67 lines), `build_params` ×2 (63) | confirmed open |
| DUP-17 incompatible provider payload APIs | cluster #10: `stream_anthropic`/`stream_openai_responses` ×2 (55 lines) | confirmed open |
| DUP-22 scheduling golden table | not re-measured | unchanged |
| DUP-23…DUP-28 | not re-measured; Rust scan shows 36 boilerplate `new` constructors across storage repos (N-03) | unchanged |
| DUP-29 goal-plan helpers | `apply_goal_plan` 230 lines and `generate_goal_plan` 91 lines still byte-identical between `phoenix-api` and `phoenix-api-kernel` | confirmed open |
| DUP-30 plugin registration guard | `44e8dbed` is a WIP checkpoint ("tests queued") | in progress, not verified |
| DUP-31 endpoint manifest | generator landed (`b7fa8018`); 4 unresolved bindings and the checker const-resolution fix remain | advanced, still open |
| DUP-32 raw fetch surfaces | not re-measured | unchanged |
| DUP-33 two deployed web builds | not re-measured | unchanged |
| DUP-34 remaining frontend duplication | 91 duplicate exported names, 8 exact function clusters (top: `Panel`, `capturingFetch`, `mentionSections`), `formatUptime`/`ramTone` still ×2 between `SystemMonitorSection` and `VitalsSection`, project DTO nullability drift still present | open |
| DUP-35/DUP-36 PowerShell | Waves 0–4 complete; Wave 6 shim retirement pending one release window | advanced, still open |
| DUP-37…DUP-39 | not re-measured | unchanged |
| DUP-40 repeated warnings | not re-measured (`7132cd92` is a WIP checkpoint) | unchanged |
| DUP-41 store output discarded | not re-measured (`51f7edcc` is a WIP checkpoint) | unchanged |
| DUP-42…DUP-44 | not re-measured | unchanged |

## New findings

| ID | Finding | Evidence |
|---|---|---|
| N-01 | **Crate-extraction leftovers:** `phoenix-agent-terminal-ui` still contains whole-file copies of extracted `phoenix-tui-*` modules. `daemon_client.rs` (708 lines) and `direct_transport.rs` (611 lines) are byte-identical to `phoenix-tui-daemon-client` counterparts (SHA-256 match); `keybindings.rs` (583 lines) differs slightly from `phoenix-tui-keybindings/src/keybindings/mod.rs` but 8+ functions are identical (`rebuild`, `stringify_value`, `spawn_mock_worker`, `read_peer_auth_response`, tests). Extraction commit: `9c8dc401`. | `scan-rust-identical-files.mjs`, `scan-rust-fnclusters.mjs`; `Get-FileHash` pairs |
| N-02 | **Mixed test loaders:** 13 test files import `tests/support/test-modules.mjs` yet still hand-roll an inline `ts.transpileModule` + `data:text/javascript` loader for another module (e.g. `auth-session.test.mjs`, `ui-legibility.test.mjs`). The register's "24 examined-and-skipped remainder" implied the strict pattern was exhausted; mixed usage was not recorded. | test-loader scan |
| N-03 | **Storage constructor boilerplate:** two distinct 6-line `new(...)` bodies repeat 21 and 15 times across `phoenix-storage-*-repos`. Exact duplicates, but merging constructors buys little; treat as boilerplate, not a consolidation target. | Rust scan clusters #8/#13 |
| N-04 | **Divergent local helpers:** `asString` is defined locally 3× with different semantics (`bot-capabilities.ts:98` returns `string\|null`, `bot-model-config.ts:216` returns `""`, `bot-working-status.ts:98` multiline); `asRecord` is redefined non-null in `group-activity.ts:164` and `supervision.ts:62`; `optNum` is wrapped with `coerce:true` in `systemMonitor.ts:167`. `asBool` has no local definition. | helper scan |

## Divergent — do not merge

These share a name (or a body shape) but not semantics; keep separate or rename:

- `Tone` ×5 — five different vocabularies (semantic, traffic-light, sentinel, Tailwind palette).
- `formatDuration` ×3 — different units/signatures (`activity.ts` timing+now, `network-wait-view.ts` seconds, `war-room-model.ts` ms).
- `decideApproval` ×4 — company vs policy vs workforce vs utilities endpoints differ (only policy-vs-workforce was ever the same endpoint).
- `asString` ×3 — nullable vs empty-string vs multiline semantics (N-04).
- `asRecord` local in `group-activity.ts` / `supervision.ts` — non-null `Record` return vs the nullable canonical `api-envelope.ts` helper.
- `optNum` in `systemMonitor.ts` — a `coerce:true` wrapper, not the canonical parser.
- `Section`/`Notice`/`Row` in `components/bots/detail-primitives.tsx` vs `components/ui.tsx` / `lib/api-envelope.ts` — different contracts.
- `BotDetailPanel` ×2 — read-only drawer vs PATCH editor (documented intentional split).
- `record`/`rows` in `lib/phoenix/transform.ts` vs `lib/api-envelope.ts` — `{}` default vs `null`; relay layer by design.
- `formatUptime`/`ramTone` between `SystemMonitorSection` and `VitalsSection` are exact copies, but the two screens intentionally have different density/polling; share the helper, not the screen.

## Caveats

- The frontend function-cluster and Rust cluster scans are hash-based approximations:
  bodies are compared after comment stripping and whitespace normalization, so a
  one-token difference splits a cluster. Counts are comparable across dates only when
  the same method is used; the 2026-12-05 audit did not preserve its script.
- The Rust scan counts test functions and trait boilerplate; clusters #6, #8 and #13
  are annotated accordingly.
- The 220 duplicate-type-name figure from 2026-12-05 could not be reproduced
  (48 exported-only, 303 including non-exported). Do not use 220 as a before/after gate.
