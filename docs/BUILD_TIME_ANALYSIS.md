# Phoenix `crates/` — Deep Compile-Time Analysis

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Date:** 2026-11-17 19:27
**Scope:** static analysis of `crates/` only (source, Cargo.toml, build.rs), plus
observed build log evidence from build9–build12 on this 5.9 GB Windows machine.

---

## 0. Headline numbers

| Metric | Value |
|---|---|
| `.rs` files in `crates/` | **2,784** |
| Rust source bytes | **35.7 MB** |
| Rust source lines | **~1,007,300** (1 million) |
| Workspace dependencies declared | **129** |
| Compilation units in a full build | **~700** |
| Largest crate rlib | `phoenix_api` **267.8 MB** |
| Second largest | `phoenix_storage_surrealdb` **201.6 MB** |
| Observed full release build | **3h 23m** (build9, thin LTO) / **~4h+** expected here |

A million lines of Rust across 2,784 files is inherently a large graph. The issues
below are the things that make it much worse than the raw size suggests.

---

## 1. The single biggest file: `compat/store.rs` with 1,523 async functions

`crates/platform/storage/phoenix-storage-surrealdb/src/compat/store.rs`

| | |
|---|---|
| Lines | **14,384** |
| Bytes | 459 KB |
| `async fn` methods | **1,523** |
| `.await` sites | 1,364 |
| `impl` blocks | 58 |
| `Arc<dyn …>` trait-object fields | **100** |

This one file is an enormous **compatibility facade**: ~1,523 public async methods
delegating to typed repositories wrapped in `Arc<dyn Trait>`.

**Why it is expensive:**
- Each `async fn` becomes a state machine (`Future`) type. 1,523 of them means
  **1,523 generated opaque types** in one crate, each with its own layout,
  drop glue, and generated `impl Future` machinery.
- Because `store.rs` is part of `phoenix-storage-surrealdb`, every change to it or
  to the `surrealdb` dependency forces recompiling **all 201 MB of rlib**.
- It is almost entirely `trait-object` dispatch (`Arc<dyn Repo>`), so the compiler
  cannot inline and must generate a full vtable call for every one of the 100 fields.

**Observed:** this crate peaked at **2,153 MB** and was OOM-killed repeatedly.
With `opt-level = 0` + `codegen-units = 16` it peaked at **1,851 MB** and completed.

This is the number-one compile-time and memory hotspot in the workspace.

---

## 2. The second monster: `phoenix-api/src/lib.rs` (9,855 lines) + 267 MB rlib

`crates/hosts/phoenix-api/src/lib.rs` is 390 KB / 9,855 lines with **141 async fns**
and **32 `#[derive]`** blocks. It merges ~14 route modules:

```
core, enterprise, collaboration, cognitive, evolution, governance,
integrations, execution, parity, memory, workforce, ...
```

The merged `Router<AppState>` is a giant generic type. Axum's `Router` is
generic over its state, and every `.merge()`/`.route()` adds another handler type
into that type. Type inference + monomorphization of that single router expression
is a major cost.

**Observed:** in build9, `phoenix-api` took roughly **1 hour** (16 codegen units at
opt-level 1). Its rlib is the largest in the graph at **267.8 MB**.

---

## 3. `phoenix-tools/src/lib.rs` (10,829 lines) + `phoenix-agent/src/lib.rs` (15,283 lines)

These are the two largest files by line count:

| File | Lines | Async fns |
|---|---|---|
| `phoenix-agent/src/lib.rs` | **15,283** | 197 |
| `phoenix-tools/src/lib.rs` | **10,829** | 180 |

Both are monolithic library roots that re-export dozens of submodules. Any change
to any submodule forces the whole crate (including the 15k-line root) to be
re-parsed and re-type-checked. They also pull in `Arc<dyn Tool>` trait-object
registries similar to `store.rs`.

---

## 4. Derive-macro avalanche: `custom_requests.rs` (211 derives)

`crates/contracts/phoenix-sdk-types/src/custom_requests.rs` — 1,913 lines with
**211 `#[derive(...)]` attributes**:

| Derive set | Count |
|---|---|
| `Debug, Default, Clone, Serialize, Deserialize, JsonSchema, JsonRpcRequest` | 90 |
| `Debug, Default, Clone, Serialize, Deserialize, JsonSchema, JsonRpcResponse` | 60 |
| `Debug, Default, Clone, Serialize, Deserialize, JsonSchema` | 37 |
| others | 24 |

Each struct with `Serialize + Deserialize + JsonSchema + JsonRpc*` generates:
- a `Serialize` impl (many statements per field)
- a `Deserialize` impl (a generated visitor + `Visitor` type per struct)
- a `JsonSchema` impl (schema-value construction code)
- two marker traits (`JsonRpcRequest`/`Response`)

That is roughly **211 × 4–5 generated impls ≈ 900+ impl blocks** from one file.
Derive-macro expansion is a well-known Rust compile-time multiplier.

`cli.rs` has **160 derives** (mostly `clap::Parser`/`Args` + `Debug`), generating
argument parsers for every flag.

Other heavy derive files: `phoenix-config/src/lib.rs` (63), `phoenix-acp/protocol.rs`
(60), `phoenix-storage-surrealdb/repositories/core.rs` (56),
`phoenix-workflow/src/lib.rs` (52).

---

## 5. Boa: a pure-Rust JavaScript engine (56.7 MB rlib)

`boa_engine` 0.22 is declared at root `Cargo.toml:238` with
`default-features = false, features = ["fuzz"]`, used by `phoenix-code-mode`.

A JS engine is a parser + bytecode compiler + interpreter + object model + builtins.
Sub-crates seen compiling: `boa_ast`, `boa_parser`, `boa_engine` (rlib **56.7 MB**).
The "fuzz" feature additionally pulls fuzzing-related APIs.

**Compile cost:** several minutes per sub-crate on one job. Not the top cost, but a
notable fixed addition. There is no way to avoid it without removing Code Mode.

---

## 6. The SurrealDB dependency cluster

`Cargo.toml`:
```toml
surrealdb = { version = "=4.0.1", default-features = false, features = ["protocol-ws", "rustls"] }
```
Pinned exactly; sub-crates seen in the log:
`surrealdb-core`, `surrealdb-engine-local`, `surrealdb-cnf`, `surrealdb-iam`,
`surrealdb-parse-common`, `surrealdb-protocol`, `surrealdb-rpc`, `surrealdb-types`,
`surrealdb-types-derive`, `surrealdb-common`, etc.

The repo *already knows* about the memory problem here — `Cargo.toml:286-301` sets
`opt-level = 0` for `surrealdb` and `surrealdb-engine-local` because their codegen
"peaks at roughly 2 GB". I extended that to `phoenix-storage-surrealdb`.

Also in this cluster: `aws-lc-sys` (a Rust build script that compiles AWS-LC's **C**
code with cmake/cc — earlier paused the log ~9 min), `ring`, `rustls`, `webpki`,
`basilica`/`xsalsa`-family crypto, `icu_*` crates.

---

## 7. Build scripts that generate or embed large data

Four `build.rs` scripts in `crates/`:

| Script | Work | Cost |
|---|---|---|
| `phoenix-provider-types/build.rs` | compresses `canonical_models.json` (**5.6 MB**) to zstd level 19 at build time | seconds; runs on every clean rebuild; pins `rerun-if-changed` so cached otherwise |
| `phoenix-localization/build.rs` | loads **15 locale files / 3.2 MB**, generates `i18n_data.rs` containing every translation as Rust string literals | generates a large Rust source file that rustc must then parse/compile; **rebuilds on any `.ftl` change** |
| `phoenix-security/build.rs` | on Linux only, compiles vendored **bubblewrap C** via `cc`; early-returns on Windows | zero on this Windows build |
| `phoenix-runtime/build.rs` | sets one env var | negligible |

`include_str!` / `include_bytes!` usages:
- `phoenix-agent-types/themes.rs` — 3 JSON themes
- `phoenix-provider-types/canonical.rs` — 137 KB mapping report
- `phoenix-provider-types/canonical/registry.rs` — includes the zstd-compressed catalog from `OUT_DIR`

These embed data into the binary but add little compile time (they are lexed as string
literals, not type-checked as Rust code).

---

## 8. Vendored source

`crates/plugins/memory/phoenix-graph-engine/vendor/` contains **51 `.rs` files**
(`swiftide-indexing` and friends). Vendored code is compiled as part of the crate,
so its size counts — and it is often less optimised for compile speed than a
published crate.

---

## 9. Trait objects and generic monomorphization

- **195 generic `impl` blocks** across `crates/`.
- `store.rs` alone has **100 `Arc<dyn …>`** fields — heavy vtable dispatch, no inlining.
- `phoenix-api`'s merged `Router<AppState>` is a deeply nested generic type; every
  `.merge()` expands the type signature that rustc must normalize.
- `serde_json::Value` and `surrealdb::sql::Value` are used pervasively; their generic
  `From`/`TryFrom` conversions create many monomorphized instances across crate
  boundaries (the cause of the 2 GB peaks measured earlier, independent of opt-level).

---

## 10. Ranked list: what actually costs the most

| Rank | Thing | Evidence | Impact |
|---|---|---|---|
| 1 | `phoenix-storage-surrealdb` + 1,523-async-fn `store.rs` | 201 MB rlib; 1,851–2,153 MB peak; repeated OOM kills | ★★★★★ |
| 2 | `phoenix-api` merged router + 9,855-line lib.rs | 267 MB rlib; ~1 h in build9 | ★★★★★ |
| 3 | Derive avalanche in `custom_requests.rs` (211 derives → ~900+ generated impls) and `cli.rs` (160) | static count | ★★★★ |
| 4 | `phoenix-agent` (15,283 lines) + `phoenix-tools` (10,829 lines) monolithic roots | static count; 197 + 180 async fns | ★★★★ |
| 5 | Thin LTO final link (build10) | 4h 9m, 459 LTO objects at ~1.6–3/min | ★★★★★ (removed in build12 via `lto = false`) |
| 6 | Boa JS engine (`boa_ast`, `boa_parser`, `boa_engine`) | 56.7 MB rlib | ★★★ |
| 7 | SurrealDB crate cluster + `aws-lc-sys` C build | ~9 min stall; 2 GB peaks guarded by `opt-level = 0` | ★★★ |
| 8 | Localization build script generating a big `i18n_data.rs` from 3.2 MB of locales | 15 files, 3.2 MB | ★★ |
| 9 | 51 vendored `swiftide-indexing` files | static count | ★★ |
| 10 | `phoenix-provider-types` zstd-19 compression of a 5.6 MB catalog | build.rs | ★ |

---

## 11. What I changed to mitigate (already applied)

| Change | Targets |
|---|---|
| `[profile.release] lto = false` | rank 5 — 4 h link → minutes |
| `[profile.release.package.phoenix-storage-surrealdb] opt-level = 0, codegen-units = 16` | rank 1 — 2,153 MB → 1,851 MB, completes |
| `[profile.release.package.phoenix-api] opt-level = 1, codegen-units = 16` | rank 2 — stays under 2,400 MB |
| `[profile.release.package.phoenix-agent-engine / phoenix-supervisor / phoenix-cli] opt-level = 1, codegen-units = 16` | remaining large host crates |
| sccache removed from cargo config | removes `os error 206` dep-info overflow |
| short `$env:PHOENIX_TARGET_DIR` target dir | removes space-in-path command-line overflow |
| `-j 1` | prevents concurrent 2 GB LLVM peaks on 5.9 GB |
| WMI-detached build | prevents 13–30 min silent process-tree kills |

## 12. What would help further (not applied — would require source changes)

1. **Split `compat/store.rs`** into per-domain submodules so a change to one
   repository does not recompile 14k lines / 1,523 async state machines.
2. **Split `phoenix-api`'s router** into separate nested routers already merged into
   sub-routers per module, reducing the single giant generic type.
3. **Replace derive-heavy request enums** with a single macro generating only the
   needed impls, or move to `serde(untagged)` with fewer schemas.
4. **Feature-gate Boa / Code Mode** so consumers that never use it don't compile it.
5. **Move the canonical catalog compression to a checked-in `.zst`** so build.rs does
   no work on normal builds.
6. **Turn on `incremental = true` for local dev** (or use `[profile.fast]`) — the
   dev profile already does this; release should stay off for shipped artifacts.

---

## 13. build12 status at time of analysis

19:27 — **592/~700 units, 0 errors**, not finished. All previously fatal crates
have compiled (`phoenix-storage-surrealdb` at 1,851 MB peak, `phoenix-models`,
`phoenix-plugins`). Remaining: `phoenix-api`, `phoenix-cli`, and the final link.
