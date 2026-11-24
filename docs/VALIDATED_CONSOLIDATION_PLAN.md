# Validated Consolidation Plan — Non-Destructive, Reusable-Feature Edition

> **Status:** Proposed — awaiting approval per workstream
> **Prepared:** 2026-11-22
> **Supersedes:** the earlier deletion-oriented draft of this document
> **Sources:** the historical audit documents (now removed; available in git
> history) plus independent verification in this repo.

---

## 0. Non-negotiable constraints

1. **Zero deletions of existing features, files, modules, endpoints, or data.**
2. **Zero behavior changes** for any existing caller unless explicitly approved in a workstream.
3. Every duplicated implementation is **preserved** and converted into a thin, compatible wrapper around a new shared implementation.
4. "Consolidation" means **one canonical implementation + N compatibility shims**, never "one implementation and delete the rest."
5. Deprecation is expressed through documentation and `#[deprecated]`/`@deprecated` **warnings only** — never removal.
6. Every new shared piece is a **reusable public feature** with its own API, tests, and documentation.

---

## 1. Objectives

1. Establish one **canonical, reusable implementation** for each genuinely duplicated concern.
2. Keep every existing call site working **unchanged** through compatibility shims.
3. Migrate callers incrementally to the canonical API, at their own pace.
4. Eliminate *drift risk* by making shims delegate to the canonical source, so old and new paths always agree.
5. Preserve all intentional mirrors, test fixtures, seed data, and local-first defaults.

---

## 2. Architecture pattern — canonical + shim

For every duplicated concern, introduce this shape:

```
┌─────────────────────────────────────────────┐
│  Canonical reusable module (one per domain)  │
│  - public API                                │
│  - owns the single source of truth           │
│  - full unit tests                           │
└───────────────────────┬───────────────────────┘
                        │ delegates
        ┌───────────────┼────────────────┐
        ▼               ▼                ▼
   existing #1     existing #2     existing #3
   (thin shim)     (thin shim)     (thin shim)
   same public signature, marked deprecated
```

Migration sequence per concern:
1. **Add** canonical module + tests. No callers changed.
2. **Convert** each existing implementation into a delegating shim with identical signature/messages. All existing tests must still pass unchanged.
3. **Add** new callers to the canonical API only.
4. **Optionally migrate** old callers one file at a time, each as its own commit.
5. Document deprecation; never remove the shim.

This guarantees at every commit: all features present, all callers working, one source of truth.

---

## 3. Validated findings status

### 3.1 Already fixed (no further work)

| Finding | Resolution |
|---|---|
| Topology ports across ~20 files | `config/endpoints.json` + `ports.rs` + `endpoints.ts` + CI drift guard (shims: fallback constants retained as canonical fallbacks) |
| `phoenix.toml` secret file paths | `${APPDATA}` + `expand_env_placeholders()` — original literal-path form still supported |
| `service.store.program` machine path | `${APPDATA}` + expansion; literal absolute paths still accepted |
| Stale `config/evolution/defaults.toml` | Synchronized to Rust defaults — file retained as documentation |
| Stale `alpha.itsPremkumar.com` domain | Replaced with Phoenix domain |
| Dead `PHOENIX_DISABLE_DEMO_SEED` | Removed from `.env` only; no feature depended on it |
| `seed/import.ps1` paths/endpoint | Runtime resolution with original explicit parameters still supported |
| Compile-time seed includes | Removed from code; seed files retained and applied to DB |

### 3.2 Rejected — no action (audit was wrong or the duplication is intentional)

| Audit claim | Verification | Decision |
|---|---|---|
| "Delete 5 orphan files in `phoenix-api/src`" | `auth.rs` has 38 live references, `ownership.rs` 11, `workflow_executor.rs` 3 | **Rejected — keep all five.** No shim needed; they are not duplicates of dead code. |
| "Delete duplicate `deploy/Dockerfile`" | Byte-identical to `.production` | **Rejected deletion.** Keep both; share content via a generated include (§7 E2). |
| "Delete 0-byte placeholder test files" | Empty but tracked | **Rejected deletion.** Keep them; add a documented marker instead. |
| "Delete parity mirror crate" | 33,121 intentional mirrored lines | **Rejected.** Keep both crates; add a regeneration gate (§7 E1). |
| Provider/model catalogs are defects | Product data, out of scope | **Keep.** |
| Test fixture credentials, mock data, local binds | Intentional | **Keep.** |

### 3.3 Open findings — non-destructive treatment

| ID | Finding | Canonical reusable feature to add | Existing code retained as |
|---|---|---|---|
| V-1 | Live OpenRouter key | Secret manager injection (user action) | `.env` kept, gitignored |
| V-2 | 4 redaction catalog references (verified) | `phoenix-security::redact::catalog` | Re-export shims |
| V-3 | 3 secret resolvers remain (verified; was 5) | `phoenix-security::secret::resolve_reference` | Delegating shims with identical errors |
| V-4 | 12 config-home chains (verified) | `phoenix-config::home::resolve()` | Delegating shims (or documented local copies where dependency direction forbids a shim) |
| V-5 | 4 `is_blocked_ip` | `phoenix-security::ssrf::is_blocked_ip` | Delegating shims with per-caller overrides |
| V-6 | 42 view IDs in 5 places | `frontend/src/lib/phoenix/view-ids.ts` | Type aliases + derived constants retaining old names |
| V-7 | Kanban vocab mismatches | **Already fixed in current code** — `frontend/src/lib/kanban.ts` documents the explicit server-vs-board mapping, `SERVER_KANBAN_STATUSES`, and an `unmapped` column so no card is hidden. No further work. | Existing mapping retained as-is |
| V-5 | IP blocking | Mostly resolved — verification found **1** implementation, not 4 | No further work |
| V-8 | 19 envelope helper copies (verified) | `frontend/src/lib/api-envelope.ts` helpers | Local re-export aliases |
| V-9 | Duplicated Kanban card form | Shared `KanbanCardForm` component | Both existing entry points kept, both render shared component |
| V-10 | Duplicate schema definitions | Canonical schema generator + consistency check | Both DDL blocks kept; SCHEMALESS marked deprecated, still emitted |
| V-11 | Duplicate Dockerfile | Shared generated fragment | Both Dockerfiles kept, both include the fragment |
| V-12 | `model_catalog.yaml` compiled in | Runtime DB override with compile-time fallback | `include_str!` fallback kept — no removal |
| V-13 | Parity mirror drift — **28 of 33 mirrored files already drifted** (verified) | `scripts/check-parity-drift.ps1` (report-only in CI, added) | Both crates kept; generator is future work |
| V-14 | `now_rfc3339`/`require_ledger!` spread | Canonical helpers | Local definitions kept as deprecated re-exports |
| V-15 | 0-byte test files | Marker file documenting intent | Files kept |

---

## 4. Reusable feature catalog

Each item below is a **public, documented, tested API** that any code may adopt. Nothing is removed.

| Feature | Location | API surface |
|---|---|---|
| Secret references | `phoenix-security::secret` | `resolve_reference(&str) -> Result<String, SecretError>`, `expand_env_placeholders` (exists) |
| Redaction catalogs | `phoenix-security::redact::catalog` | `sensitive_headers()`, `sensitive_params()`, `sensitive_json_keys()` |
| Config home | `phoenix-config::home` | `resolve() -> Option<PathBuf>`, `candidates() -> Vec<PathBuf>` |
| IP policy | `phoenix-security::ssrf` | `is_blocked_ip(&IpAddr, Policy) -> bool` |
| View IDs | `frontend/src/lib/phoenix/view-ids.ts` | `WORKSPACE_VIEW_IDS`, `type WorkspaceViewId`, `VIEW_METADATA` |
| Kanban vocabulary | `frontend/src/lib/kanban/vocabulary.ts` | `KANBAN_STATUSES`, `canonicalStatus()`, `legacyAliases()` |
| Envelope helpers | `frontend/src/lib/api-envelope.ts` | `optStr`, `optNum`, `optBool`, `record`, `countMap` |
| Kanban form | `frontend/src/components/kanban/KanbanCardForm.tsx` | Props for both existing contexts |
| Schema definitions | `phoenix-storage-surrealdb::schema::generated` | `define_tables()`, `consistency_report()` |
| Endpoint config | `config/endpoints.json` + `ports.rs`/`endpoints.ts` | Accessors + env overrides (exists) |
| Parity drift checker | `scripts/check-parity-drift.ps1` (exists) | `-ReportOnly` drift report; CI step added |
| Version manifest | `config/versions.json` (exists) | Shared Node/Rust/pnpm/SurrealDB versions |

---

## 5. Workstreams (all additive)

### A — Real bug risk: Kanban vocabulary (V-7)

1. Add `frontend/src/lib/kanban/vocabulary.ts` with canonical values **and** legacy aliases (`todo`↔`backlog`, `review`↔`in_review`).
2. Add Rust canonical enum with `FromStr` accepting both values.
3. Convert every existing vocabulary literal into a re-export from the canonical module — **all old names still exported**.
4. Add compatibility tests: legacy value read → canonical value written.
5. Update components to import from the canonical module; keep their old imports working via re-exports.

**Gate:** `pnpm typecheck`, `pnpm build`, `cargo test -p phoenix-kanban --lib`, card create/read/move smoke test.

### B — Secret & config convergence (V-2, V-3, V-4, V-5)

1. `B1`: Add canonical secret resolver with all four reference forms. Convert 5 existing resolvers into delegating shims with **identical error strings**.
2. `B2`: Add unified redaction catalog; old catalogs become re-exports.
3. `B3`: Add `phoenix-config::home`; convert the ~12 chains to delegates where dependency direction allows; where it does not, add a doc comment pointing at the canonical implementation (no code removed).
4. `B4`: Add unified IP policy; old functions become wrappers preserving their original strictness via named policy presets.

**Gate:** `cargo test -p phoenix-security --lib`, `cargo test -p phoenix-storage-surrealdb --lib`, `cargo check -p phoenix-cli --bin phoenix`.

### C — Frontend convergence (V-6, V-8, V-9)

1. `C1`: Create `view-ids.ts` as canonical. Redefine every old union/array as a derived alias so imports keep compiling.
2. `C2`: Re-export envelope helpers from `api-envelope.ts`; replace local implementations with aliases, keep all local names.
3. `C3`: Extract `KanbanCardForm`; both former duplicate blocks now render it. No entry point removed.

**Gate:** `pnpm typecheck`, `pnpm build`, Vitest unit suite.

### D — Data & schema integrity (V-10, V-12)

1. `D1`: Add canonical DDL generator + `consistency_report()`. Keep both `SCHEMAFULL` and `SCHEMALESS` blocks; mark the latter deprecated in comments but continue emitting it. Add debug-only assertion that reports divergence without failing startup.
2. `D2`: Add DB-backed model catalog override read at runtime; **keep the `include_str!` fallback untouched** so packaged builds without DB data still work.

**Gate:** `cargo test -p phoenix-storage-surrealdb --lib`, fresh-DB smoke test with both DDL blocks.

### E — Process & build hygiene (V-11, V-13, V-14, V-15)

1. `E1`: Add `scripts/generate-parity.ps1` + report-only CI drift check. Keep both crates. Flip to enforcing only after drift is zero.
2. `E2`: Create a shared Dockerfile fragment; both `Dockerfile` and `Dockerfile.production` include it. **Neither file deleted.**
3. `E3`: Add a `MARKER` comment to each 0-byte test file explaining its purpose. **No file deleted.**
4. `E4`: Add a tracked version manifest consumed by CI/Docker/installers; keep existing literals as documented overrides.
5. `E5`: Add canonical `now_rfc3339`/`require_ledger!` re-exports; keep all local definitions as deprecated aliases.

**Gate:** CI green, parity report clean, both Dockerfiles build.

---

## 6. Compatibility & rollback guarantees

- Every workstream begins with an **additive commit** (new module only) — revert is a single `git revert`.
- Every shim keeps its original signature and error text, so downstream code and scripts never need to change.
- A compatibility test suite asserts: old API and new API produce identical results for representative inputs.
- No commit in this plan removes a file, function, type, endpoint, or data record.
- Deprecation is advisory only: `#[deprecated]` / `@deprecated` annotations and documentation, never `cfg(remove)`.

---

## 7. Explicitly preserved (never touched)

- All 5 `phoenix-api/src` files the audit mislabeled as orphans.
- Both Dockerfiles and both parity crates.
- All test fixtures, mock/demo data, and seed files.
- All local-first defaults, ports, and `local-user` ownership.
- The `seed/` DB-only architecture.
- The experimental brain-agent crate (excluded from build).

---

## 8. Execution order

```
A (Kanban bug) → B (secret/config) → C (frontend) → D (data/schema) → E (process)
```

Each workstream is independently deliverable; you may stop after any of them and the tree remains fully functional.

---

## 9. Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| Shim changes alter behavior | Medium | Compatibility tests assert identical outputs; original error strings preserved |
| Kanban legacy values rejected | High | Accept both on read, emit canonical on write, tests for both |
| Schema consistency report mistaken for enforcement | Medium | Report-only; never blocks startup |
| Deprecation warnings flood builds | Low | Apply warnings to shims only, not call sites |
| View-id aliases create circular imports | Medium | Canonical module has no imports from consumers |

---

## 10. Success criteria

1. Zero features, files, endpoints, or data records deleted.
2. One canonical implementation per duplicated concern, with N working compatibility shims.
3. All existing imports and call sites still compile unchanged.
4. All new code uses canonical APIs.
5. Drift between shims and canonical source is impossible by construction (delegation).
6. Every workstream has a green build gate and a one-commit rollback.

---

## 11. Effort estimate

| Workstream | Estimate |
|---|---|
| A — Kanban vocabulary | 3–5 h |
| B — Secret/config convergence | 6–10 h |
| C — Frontend convergence | 5–8 h |
| D — Data/schema | 3–5 h |
| E — Process/build | 4–8 h |
| **Total** | **21–36 h** |

---

## 12. Decisions needed from you

1. Approve workstream order (or reorder).
2. Confirm the OpenRouter key has been rotated (V-1).
3. Confirm a DB backup exists before any schema work.
4. Confirm that **deprecation warnings only** (never removal) is acceptable for shims.
5. Choose whether to run all workstreams or stop after A (the only real bug risk).
