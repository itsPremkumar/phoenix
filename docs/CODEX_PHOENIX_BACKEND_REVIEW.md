# Codex-to-Phoenix Backend Review

**Review date:** 2026-10-18  
**Phoenix path:** `C:\Users\PREM KUMAR\Videos\phoenix`  
**Phoenix revision:** unavailable; this directory has no `.git` repository metadata. A `git status` / `git rev-parse` snapshot could not be obtained.  
**Codex source:** official `https://github.com/openai/codex`, checked out separately at `C:\Users\PREM KUMAR\AppData\Local\Temp\codex-reference-phoenix-20261018`  
**Codex ref:** `main` as fetched 2026-10-18; commit `8c076942cb70fba8e5c4732c23f1faabc4aed484` (`Allow agent messages to wake idle root sessions behind a feature flag`).  
**Scope:** backend architecture and candidate patterns only. Phoenix implementation work adapted ideas without copying Codex source or adding a Codex runtime dependency. Follow-ups added sandbox contracts, explicit shell-mode configuration, cursor-based event replay, central tool schema validation, and a call-bound approval lifecycle for one-call chat batches.

## Executive assessment

Phoenix and Codex solve overlapping agent-runtime problems but have different product and deployment scopes. Phoenix is a local Rust service with SQLite persistence, Axum APIs, a shared tool policy, plugins, and model/provider adapters. Codex is a much larger multi-surface product. Its Rust workspace contains many product-specific crates and platform-specific process/sandbox implementations. Do not add Codex as a dependency, merge its workspace, or port a crate wholesale.

Phoenix already has useful safety foundations: `PermissionPolicy` separates tool discovery from execution authorization; `PathJail` canonicalizes existing paths and rejects lexical/symlink escapes; shell use is opt-in and executable-allowlisted, runs literal argv without an implicit shell, clears most environment variables, bounds output, and kills on timeout; the agent uses cooperative Tokio cancellation; SQLite persists sequenced run/task events; configuration validates eagerly and redacts secrets on serialization. Single-call chat `Ask` now parks for explicit operator review and resumes the exact validated call once. Remaining capability gaps include task/multi-call approval continuation, process isolation beyond command bounds, and TOCTOU windows between checking a workspace path and opening it. Run-event replay uses bounded polling.

## Licensing and provenance

The inspected Codex checkout's root `LICENSE` is Apache License 2.0 and its root `NOTICE` contains OpenAI copyright plus a Ratatui-derived MIT notice. Apache-2.0 permits use, modification, and distribution subject to its conditions; if source is copied, retain applicable copyright, patent, attribution, and license notices, mark modified files, and include the license/NOTICE material as applicable. This is not a legal opinion or permission to reuse every file: inspect the exact file, history/provenance, embedded notices, assets, and dependency licenses before copying. Codex's Rust workspace declares Apache-2.0, while its broad transitive/platform dependency tree has separate license obligations. Phoenix itself declares MIT. No implementation source was copied for this report, so no Phoenix license notices were changed.

## Phoenix baseline inspected

- Workspace and crate boundaries: `Cargo.toml`; core/domain, security, config, tools, agent, API, and storage crate manifests.
- Security policy and path resolution: `crates/platform/security/phoenix-security/src/policy.rs`, `crates/platform/security/phoenix-security/src/path.rs`.
- Tool registration, filesystem operations and process execution: `crates/plugins/tools/phoenix-tools/src/lib.rs`.
- Agent run lifecycle and cancellation: `crates/plugins/agents/phoenix-agent/src/lib.rs`.
- Configuration validation and secret handling: `crates/kernel/phoenix-config/src/lib.rs`.
- Persisted events and SQLite sequencing: `crates/phoenix-storage/src/store.rs`; event model in `crates/kernel/phoenix-core/src/event.rs`.
- API authentication and event snapshot endpoint: `crates/hosts/phoenix-api/src/lib.rs`.
- Existing architecture, constraints, and known issues: `docs/PHOENIX_ARCHITECTURE.md`, `docs/KNOWN_ISSUES.md`, and the prior `docs/CODEX_RUST_RESEARCH.md`.

## Candidate mapping

| Priority / decision | Codex source at pinned commit | What it does / Phoenix applicability | Compatibility and implementation direction | Security, dependencies, obligations, and verification |
|---|---|---|---|---|
| **P0 — Adapt the approval state machine (chat single-call implemented; task/multi-call deferred)** | `codex-rs/core/src/tools/sandboxing.rs` (`ApprovalStore`, `with_cached_approval`); `codex-rs/core/src/tools/approvals.rs` (`ApprovalContext`, typed `ApprovalAction`); protocol approval types in `codex-rs/protocol/src/protocol.rs` | Phoenix now binds an approval to a persisted run/thread/tool/provider call ID, exact JSON arguments and SHA-256 digest. A local operator can approve/deny once; chat execution parks and resumes only the original call, and the runtime rechecks policy and schema before dispatch. | Phoenix uses the existing SQLite approvals table and `AwaitingApproval` state with additive migration 0008, redacted API responses, 15-minute expiry, one-time consumption, and argument erasure on resolution, cancellation, expiry or startup recovery. No remembered approvals or Codex protocol dependency. | **Implemented for one-call chat batches.** API bearer auth applies when configured; service remains loopback-only. Scheduler task suspension and multi-call batches fail closed. No UI panel. Tests cover no side effect while pending, exact call/digest binding, one-time dispatch, denial/argument erasure, expiry, and redacted API metadata. Restart recovery expires/erases but does not resume. |
| **P0 — OS process containment (contract landed; OS backend deferred)** | `codex-rs/core/README.md`; `codex-rs/linux-sandbox/README.md`; `codex-rs/windows-sandbox-rs/`; `codex-rs/sandboxing/`; platform backends under `codex-rs/core/src/tools/sandboxing.rs` | Codex routes execution through explicit sandbox policy and platform enforcement (Seatbelt on macOS, bubblewrap/Landlock paths on Linux, Windows-specific backends), and documents when requested policy cannot be enforced. Phoenix shell execution is opt-in and executable-allowlisted, but has no dedicated OS sandbox; when the operator enables an allowlisted program, it can still mutate workspace files, spawn descendants, or use inherited OS authority. | Reimplement as a separate Phoenix process-runner boundary behind a typed `SandboxBackend` interface. Begin with threat model and a single platform implementation, then report capability detection. Translate Phoenix workspace roots and network policy into OS controls; fail closed when the requested mode is unavailable. Keep unsandboxed shell disabled by default. Do not attempt to port Codex’s entire cross-platform stack. | High risk and platform-specific; requires careful process-tree termination, filesystem/network policy, namespace/token setup, escape testing, and capability reporting. Codex sandbox crates depend on multiple internal crates and system facilities, so are not drop-in modules. Verify deny-by-default on missing/unavailable backend, filesystem read/write boundaries, network denial, child process cleanup and OS-specific behavior in isolated integration tests. Any copied code must retain Apache notices and also review bundled/helper/dependency licenses. **Phoenix-owned `SandboxBackend`, `SandboxRequest`, capability types, unavailable fail-closed backend, and `disabled|trusted_local|os_enforced` mode are implemented. No OS-enforced backend exists; `os_enforced` fails validation. `trusted_local` is explicitly not isolation and should only be used for trusted local workloads.** |
| **P0 — Close file-operation TOCTOU windows** | `codex-rs/core/src/tools/sandboxing.rs`; `codex-rs/file-system/`; `codex-rs/exec-server/README.md` describes filesystem requests prepared through shared sandbox transforms | Codex funnels filesystem/process requests through a resolved policy path rather than treating a prior path-string check as the whole security boundary. Phoenix `PathJail` checks canonical paths, but `fs_write` later calls `tokio::fs::write`; an attacker able to mutate the workspace concurrently could replace a checked path/ancestor with a symlink between validation and open. | Reimplement with handle-relative/no-follow operations where supported (`openat`/`O_NOFOLLOW` style on Unix and appropriate Windows handle semantics), or use a tightly controlled temporary-file-and-atomic-replace design with parent handles and identity revalidation. Preserve workspace root boundaries and existing path API. Do not claim canonicalization alone removes races. | Platform differences matter; avoid introducing unsafe Rust without a narrow audited wrapper. Verify symlink swap/race tests, existing symlink behavior, Windows reparse points, directory replacement, and no partial writes on failure. Codex code reuse is unnecessary if standard OS primitives solve this; if copied, preserve license/NOTICE. **Not implemented.** |
| **P1 — Strengthen tool contracts and central dispatch** | `codex-rs/core/src/tools/router.rs`; `codex-rs/core/src/tools/mod.rs`; `codex-rs/protocol/src/protocol.rs`; `codex-rs/exec-server/README.md` | Codex centralizes tool calls and has typed request/response and execution lifecycle boundaries. Phoenix validates plugin/built-in arguments centrally and routes `Ask` decisions through the exact-call approval lifecycle. This is a conceptual match; Phoenix does not need Codex's protocol. | Keep Phoenix’s provider-facing tool contract and plugin ABI/versioning. Continue toward typed `ToolInvocation`/`ToolOutcome` carrying call ID, policy decision, approval state, result, bounded output and cancellation. | Schema validation is not authorization; runtime policy and handler checks remain authoritative. Current validator is a bounded JSON Schema subset, not complete compliance. **Argument validation and chat approval lifecycle implemented; task/multi-call continuation remains deferred.** |
| **P1 — Durable event replay (implemented; bounded polling)** | `codex-rs/exec-server/README.md` process/event protocol; `codex-rs/protocol/src/protocol.rs` typed protocol/event structures; `codex-rs/core/src/tools/router.rs` cancellation threaded through calls | Phoenix adds `GET /api/runs/{id}/events/stream`, which replays SQLite events after an exclusive `Last-Event-ID` sequence and then polls in bounded pages until the run reaches a terminal state. | Phoenix-owned SSE contract reuses existing SQLite sequence IDs; no new database or Codex transport dependency. The API checks the run exists and rejects negative/future cursors. | **Implemented.** API/storage tests cover ordered replay and future-cursor rejection. Polling cost, slow-client behavior, and cross-process event arrival are not benchmarked. |
| **P1 — Tighten typed configuration (partial)** | `codex-rs/config/src/config_toml.rs` (`#[schemars(deny_unknown_fields)]`, approval and sandbox fields); `codex-rs/core/README.md` documents policy/backend compatibility | Phoenix rejects unknown fields for `SecurityConfig` and `ToolsConfig`, adds `security.process_sandbox`, defaults to disabled, requires explicit `trusted_local` for shell, and rejects `os_enforced` while no backend exists. | Phoenix-owned enum/config validation; other sections remain permissive to avoid unreviewed compatibility breakage. | **Partially implemented.** Focused config tests and shipped example pass; strictness for other nested sections remains deferred pending compatibility review. |
| **P2 — Keep and extend bounded head/tail output** | `codex-rs/utils/output-truncation/src/lib.rs` (`truncate_text`, `truncate_mcp_tool_result`, token/byte policy) | Preserves useful portions of long output and carefully re-budgets serialized MCP results. Phoenix already has independently authored head/tail UTF-8-safe byte truncation in `ToolOutput::truncate_to`, with structured payload accounted for under a common cap. | **Reuse Phoenix implementation; adapt only if evidence shows a gap.** Do not add Codex dependency or duplicate truncation utilities. Potential follow-up is token-budget-aware trimming only if provider tokenizer support is measured and designed. | Current Phoenix caps are byte-based and appropriate for local bounded storage; token counts are not exact. Regression checks should ensure the serialized API/model payload stays bounded, including escaped JSON/plugin/MCP shapes. Existing Codex research note says this feature was previously adapted; this review found no change warranted. **Existing Phoenix behavior; no change in this review.** |
| **P2 — Use bounded orchestration limits as a design check** | `codex-rs/config/src/config_toml.rs` agent fields such as `max_concurrent_threads_per_session` and `max_depth`; current-turn source also includes agent/workforce components | Explicit concurrency/depth caps prevent unbounded delegation. Phoenix already has bounded `orchestrator.max_concurrency`, bounded task planning, persisted swarm and bot lifecycle, and a max tool-loop/worker structure; the Codex-specific gap worth considering is maximum nested delegation depth, if Phoenix later permits recursive agent spawning. | Retain Phoenix limits and add a delegation-depth limit only if nested agent spawning becomes a real feature. Persist parent/child relationships and cancellation propagation in Phoenix SQLite rather than importing Codex agent graph code. | Ensure child cancellation, budgets and tool policies cannot widen through specialization. Verify concurrency and recursive-spawn caps. Codex's agent/workforce subsystems are much larger and internally coupled. **Existing concurrency cap; depth extension deferred.** |
| **Exclude — Codex product and transport stack** | `codex-rs/app-server*`, cloud/auth/account/provider backends, Codex protocol workspace, UI/TUI, cloud/task products | These support Codex product surfaces, account models, transports, and compatibility contracts beyond Phoenix’s local-only service. | Do not port or depend on these crates. Phoenix has its own Axum API, provider adapters, SQLite model, and local configuration. Define Phoenix-owned contracts if interoperability later becomes a stated requirement. | Huge internal dependency graph, unrelated auth/product assumptions, and broad notice/dependency burden. Reusing them would couple Phoenix to Codex rather than adapt a small idea. **Excluded.** |

## Prioritized Phoenix implementation plan

### Stage 0 — Preserve the current boundary

1. Keep shell disabled unless an operator explicitly enables it and supplies a non-empty executable allowlist; this is a command-selection control, not an OS sandbox. Keep the API bound to loopback until resource-level authentication/authorization is complete.
2. Keep all role, bot, plugin and model output from granting capabilities. Tool discovery is advisory; runtime policy remains authoritative.
3. Before a reusable Codex code change, record exact source commit/path, inspect file history and embedded headers, determine all copyright holders and dependencies, preserve license/NOTICE, mark modifications, and have the project’s license inventory updated. Prefer reimplementation when it avoids substantial internal coupling.

### Stage 1 — Approval workflow (chat single-call path implemented)

1. **Implemented:** additive SQLite columns bind requests to run/thread/tool/call/argument digest, actor and expiry; create/decide/consume are transactional and audited.
2. **Implemented:** `/api/approvals` lists only redacted pending metadata; decision and resume routes are subject to configured API bearer auth.
3. **Implemented:** one-call chat turns park; resume dispatches the exact approved JSON once after current policy/schema checks. Denials are returned as tool results without executing the tool.
4. **Implemented:** expiry, cancellation and process recovery clear retained args and fail/cancel the parked run. No persistent “allow all” cache exists.
5. **Remaining:** task-worker lease-safe suspension, multi-call approval continuation, UI review panel, restart resume, and migration acceptance tests. These remain fail-closed or terminate safely.

### Stage 2 — Process isolation and process-tree lifecycle

1. Write platform threat models for Windows, Linux and macOS separately; identify required filesystem/network restrictions and detectable OS capabilities.
2. Implement a Phoenix `SandboxBackend` abstraction with `Unavailable` as a real fail-closed outcome. Keep current shell tool inaccessible unless the configured required sandbox is active, or make the operator explicitly accept a clearly documented reduced mode only for trusted local tasks.
3. Add bounded process-tree termination, no unintended inherited handles/env/secrets, working-directory containment, and explicit network policy.
4. Test supported OS backends in isolated integration environments; include negative tests for missing runtime facilities and sandbox escape attempts.
5. Only then consider enabling shell for prompts with untrusted content.

### Stage 3 — Filesystem race resistance

1. Replace path-check-then-open writes with handle-relative operations or an equivalent platform-reviewed design.
2. Add protection for symlink/reparse point replacement, parent directory swaps, and atomic writes.
3. Add adversarial race tests for reads, writes, list operations and shell cwd resolution.

### Stage 4 — Event replay and protocol hardening

1. Add a cursor-based SSE stream that replays persisted events and then continues live without gaps.
2. Define duplicate, gap, retention and slow-client semantics; cancellation remains tied to Tokio cancellation tokens.
3. Add reconnect and backpressure tests before changing the UI or public API consumers.

### Stage 5 — Configuration and orchestration follow-up

1. Reject unknown security-critical TOML keys, with migration notes and sample-config coverage.
2. Add sandbox capability diagnostics; reject unsupported restrictive modes instead of silently falling back.
3. Add delegation depth only when nested orchestration exists and can be bounded, audited and cancellation-linked.

## Verification performed for this review

- Inspected Phoenix workspace manifests, architecture/known-issues notes, permission policy, filesystem jail, built-in tools and process runner, configuration validation, agent cancellation, SQLite event sequencing, and the run-events API.
- Cloned the official Codex repository to a separate temporary directory, checked out `main` as fetched on 2026-10-18, recorded commit `8c076942cb70fba8e5c4732c23f1faabc4aed484`, and read the root `LICENSE`, `NOTICE`, Rust workspace manifest, relevant sandbox/approval/config/output-truncation source, file headers, and process/event protocol documentation. The local Codex checkout is depth-limited, so prior file history was not available for review; no Codex source was copied, so implementation provenance/derivative-source checks were not needed.
- Implementation follow-up changed Phoenix code only: added exclusive SQLite cursor queries, `/api/runs/{run_id}/events/stream`, typed process-sandbox contract with fail-closed unavailable backend, explicit process mode configuration, and unknown-field rejection for security/tools config. No Codex source or runtime dependency was added.
- A later focused improvement added central pre-dispatch argument validation for registered plugin and built-in tools, with a 2 MiB serialized-argument limit and recursion bound. The validator implements a documented subset of JSON Schema; it does not replace policy authorization or handler-level validation. No new dependency was added.
- The approval follow-up added migration `0008_call_bound_approvals.sql`, SQLite create/decide/consume/expiry/revocation operations, run parking/resumption, the redacted `/api/approvals` inbox/decision/resume endpoints, and one-time `execute_approved` dispatch. Resource-budget accounting is checkpointed with the parked run; approval wait time remains part of wall-clock limits, while an already-counted authorized tool call is not incorrectly rejected at the limit during resume. Malformed checkpoint/args and digest mismatch revoke and erase the pending approved arguments. Task and multi-call suspension fail closed. No Codex code/dependency was added.
- After the approval change, focused tests passed: agent 10, API 18, core 46, storage 31, and tools 15 (120 total), plus doc tests. `cargo check --workspace -j 1` passed. Changed crates were formatted with `cargo fmt -p phoenix-agent -p phoenix-api -p phoenix-storage -p phoenix-tools -p phoenix-core`. Earlier `cargo fmt --all -- --check` reported pre-existing formatting differences in untouched `phoenix-observability` files.
- Phoenix repository revision and local diff status could not be verified because the supplied Phoenix path is not a Git worktree.

## Source references at the pinned Codex commit

Replace `{commit}` below with `8c076942cb70fba8e5c4732c23f1faabc4aed484` for immutable links.

- Root license: `https://github.com/openai/codex/blob/{commit}/LICENSE`
- Root notices: `https://github.com/openai/codex/blob/{commit}/NOTICE`
- Rust workspace/crate layout: `https://github.com/openai/codex/blob/{commit}/codex-rs/Cargo.toml`
- Approval cache and sandbox coordination: `https://github.com/openai/codex/blob/{commit}/codex-rs/core/src/tools/sandboxing.rs`
- Approval context/actions: `https://github.com/openai/codex/blob/{commit}/codex-rs/core/src/tools/approvals.rs`
- Approval and sandbox protocol types: `https://github.com/openai/codex/blob/{commit}/codex-rs/protocol/src/protocol.rs`
- Platform sandbox behavior/support matrix: `https://github.com/openai/codex/blob/{commit}/codex-rs/core/README.md`
- Linux sandbox: `https://github.com/openai/codex/blob/{commit}/codex-rs/linux-sandbox/README.md`
- Windows sandbox crate: `https://github.com/openai/codex/tree/{commit}/codex-rs/windows-sandbox-rs`
- Configuration types: `https://github.com/openai/codex/blob/{commit}/codex-rs/config/src/config_toml.rs`
- Output truncation: `https://github.com/openai/codex/blob/{commit}/codex-rs/utils/output-truncation/src/lib.rs`
- Exec protocol and filesystem/process boundary: `https://github.com/openai/codex/blob/{commit}/codex-rs/exec-server/README.md`
- Process tool routing/cancellation: `https://github.com/openai/codex/blob/{commit}/codex-rs/core/src/tools/router.rs`






