# Compile-Time Optimization Plan (2026-12-06)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** this is a plan, not an applied change. The diff
> snippets below are ready to apply one workstream at a time, but they are not
> applied yet. Apply them only when the shared Cargo build queue is idle
> (`docs/BUILD_SPEED_MASTER_PLAN.md` §6: one variable per measurement).

**Goal:** Cut cold-build and rebuild time by removing a second TLS crypto
stack, adding an opt-in compile cache, feature-gating three heavy tool
subsystems, and tightening the dev/test codegen profile.

**Architecture:** Four independent workstreams, ordered by
benefit/risk: W1 (ring-only TLS), W2 (sccache, opt-in), W3 (feature gates),
W4 (profile + generated constants). Each has an exact patch, a verification
command, a risk, a rollback, and an expected effect.

**Evidence date:** 2026-12-06. Versions are the resolved ones in
`Cargo.lock` at that date (`rustls 0.23.46`, `aws-lc-rs 1.19.0`,
`aws-lc-sys 0.47.0`, `ring 0.17.14`, `reqwest 0.12.28` / `0.13.5`,
`surrealdb 4.0.1`, `sccache 0.19.0`).

## Global constraints

- **Do not run cargo or edit any `Cargo.toml` while the shared Cargo queue is
  running.** A manifest edit invalidates the queue's fingerprints and can cost
  hours. The only change shipped with this plan is the plan document and
  `powershell/build/Enable-Sccache.ps1`.
- No embedded database engine; no `kv-mem`/`kv-surrealkv` (AGENTS.md).
- Never weaken or delete tests or gates (AGENTS.md).
- Never set machine-wide or user-wide environment variables. W2 sets
  `RUSTC_WRAPPER` in the current PowerShell process only.
- Measure before adopting: cold build → warm no-op → one-line incremental →
  link time (BUILD_SPEED_MASTER_PLAN.md §6). Revert and record a null result
  if a workstream does not win.

## Evidence

| Finding | Evidence |
|---|---|
| Both TLS crypto providers are compiled | `Cargo.lock`: `rustls 0.23.46` depends on both `aws-lc-rs 1.19.0` and `ring 0.17.14`; `aws-lc-sys 0.47.0` is in the lock. |
| The workspace itself selects aws-lc-rs | `crates/platform/runtime/phoenix-utils/Cargo.toml:34` (`features = ["std", "aws_lc_rs"]`), `crates/plugins/agents/phoenix-ai-utils/Cargo.toml:21` (`"aws-lc-rs"`), `crates/plugins/agents/phoenix-agent-ai/Cargo.toml:50-54`, `crates/plugins/models/phoenix-models/Cargo.toml:76-77` (`rcgen`/`tokio-rustls` `aws_lc_rs`), `crates/platform/runtime/phoenix-runtime/Cargo.toml:31` (`iroh` `tls-aws-lc-rs`). |
| reqwest 0.13's `rustls` feature hard-selects aws-lc-rs | reqwest 0.13.5 `Cargo.toml`: `rustls = ["__rustls-aws-lc-rs", ...]`, `__rustls-aws-lc-rs = ["hyper-rustls?/aws-lc-rs", "tokio-rustls?/aws-lc-rs", "rustls?/aws-lc-rs", "quinn?/rustls-aws-lc-rs"]`. Used in `phoenix-ai-utils:19`, `phoenix-ai-oauth:11`, `phoenix-ai-providers:23`, `phoenix-agent-ai:29`. |
| reqwest 0.12 already selects ring | reqwest 0.12.28 `Cargo.toml`: `rustls-tls = ["rustls-tls-webpki-roots"]` and `rustls-tls-webpki-roots = [... "__rustls-ring"]`. There is **no** public `rustls-tls-ring` feature in 0.12.28. |
| rust-lld is already the linker | `%USERPROFILE%\.cargo\config.toml`: `[target.x86_64-pc-windows-msvc] linker = "rust-lld.exe"`; `rust-toolchain.toml:2`. No work needed. |
| Heavy optional crates | `lopdf` in `phoenix-mcp` (`Cargo.toml:49`, optional, behind `computer-controller`), `rust_xlsxwriter` in `phoenix-documents` (`Cargo.toml:34-36`, not optional), six tree-sitter crates in `phoenix-codegraph` (`Cargo.toml:18-40`) and `phoenix-graph-engine` (`Cargo.toml:42-59`). |
| `MODEL_COUNT` is a compiled constant with no Rust consumer | `crates/contracts/phoenix-model-config/src/rules_generated.rs:70-71`; `docs/consolidation/audits/config-read-inventory.md:69` ("none in Rust"). |
| Current dev/test profile | Root `Cargo.toml:535-546` (`debug = "line-tables-only"`, deps `opt-level = 1`); repo `.cargo/config.toml` already forces `[profile.dev] debug = 0`, `[profile.test] debug = 0`, `incremental = true`. |
| sccache installed, but previously rejected | `where.exe sccache` → `C:\Users\PREM KUMAR\.cargo\bin\sccache.exe` (0.19.0); `%USERPROFILE%\.cargo\config.toml` documents a Windows 32,767-char command-line overflow (os error 206) and repeated server shutdowns under memory pressure; `docs/BUILD_SPEED_MASTER_PLAN.md:125` records the same rejection. |

## Workstream summary

| # | Change | Expected effect | Risk |
|---|---|---|---|
| W1 | Ring-only rustls | Drops the `aws-lc-sys` C/CMake build (~69 MB vendored) and one provider from every TLS link | Medium: ring cannot verify ECDSA P-521 |
| W2 | Opt-in sccache wrapper | Reuses compiled objects across target dirs/branches | Low: opt-in per shell; known Windows cmdline limit |
| W3 | Feature-gate lopdf / rust_xlsxwriter / tree-sitter | Skips heavy C parsers and a large Rust crate in builds that do not need them | Medium: behavior is feature-dependent |
| W4 | `opt-level = 0` for dev deps + `MODEL_COUNT` decoupling | Less LLVM work per dependency; fewer hub-crate recompiles | Low: slower runtime in dev |

---

## W1: Ring-only TLS

### Rationale

`rustls` is compiled with both `ring` and `aws-lc-rs`. `aws-lc-sys` vendors
~69 MB of C and builds it with CMake/clang/NASM, while `ring` vendors ~8.5 MB.
Only one provider is needed at runtime, and the workspace already installs an
explicit default provider at startup
(`crates/platform/runtime/phoenix-utils/src/rustls_provider/mod.rs`, called
from `crates/hosts/phoenix-cli/src/server/serve.rs:225`). Choosing ring removes
the larger C build and keeps the provider that reqwest 0.12 already selects.

### Exact patch

**1. Root `Cargo.toml`** — add one workspace dependency (keep the reqwest 0.12
line as it is; in 0.12.28 `rustls-tls` already expands to `__rustls-ring` and
there is no `rustls-tls-ring` feature to name):

```diff
 [workspace.dependencies]
+rustls = { version = "0.23", default-features = false, features = ["ring", "std", "tls12"] }
 ...
 # unchanged: reqwest 0.12 already selects ring via `__rustls-ring`
 reqwest = { version = "0.12", default-features = false, features = ["json", "stream", "gzip", "rustls-tls"] }
```

**2. Workspace crates that declare rustls directly:**

```diff
--- a/crates/platform/runtime/phoenix-utils/Cargo.toml
+++ b/crates/platform/runtime/phoenix-utils/Cargo.toml
@@
-rustls = { version = "0.23", default-features = false, features = ["std", "aws_lc_rs"] }
+rustls.workspace = true
```

```diff
--- a/crates/plugins/agents/phoenix-ai-utils/Cargo.toml
+++ b/crates/plugins/agents/phoenix-ai-utils/Cargo.toml
@@
-rustls = { version = "0.23", default-features = false, features = ["aws-lc-rs", "std", "tls12"] }
+rustls.workspace = true
```

```diff
--- a/crates/plugins/agents/phoenix-agent-ai/Cargo.toml
+++ b/crates/plugins/agents/phoenix-agent-ai/Cargo.toml
@@
-rustls = { version = "0.23", default-features = false, features = [
-    "aws-lc-rs",
-    "std",
-    "tls12",
-] }
+rustls.workspace = true
@@ dev-dependencies
-rcgen = { version = "0.14", default-features = false, features = ["pem", "aws_lc_rs"] }
-tokio-rustls = { version = "0.26", default-features = false, features = ["aws_lc_rs", "tls12"] }
+rcgen = { version = "0.14", default-features = false, features = ["pem", "ring"] }
+tokio-rustls = { version = "0.26", default-features = false, features = ["ring", "tls12"] }
```

**3. reqwest 0.13 consumers** — `rustls-no-provider` keeps reqwest's TLS
plumbing but stops it from forcing aws-lc-rs; the process provider is installed
once at startup:

```diff
--- a/crates/plugins/agents/phoenix-ai-utils/Cargo.toml
+++ b/crates/plugins/agents/phoenix-ai-utils/Cargo.toml
@@
-reqwest = { version = "0.13", default-features = false, features = ["json", "rustls", "gzip", "http2"] }
+reqwest = { version = "0.13", default-features = false, features = ["json", "rustls-no-provider", "gzip", "http2"] }
```

Apply the same substitution in:

- `crates/plugins/agents/phoenix-ai-oauth/Cargo.toml:11`
- `crates/plugins/agents/phoenix-ai-providers/Cargo.toml:23`
- `crates/plugins/agents/phoenix-agent-ai/Cargo.toml:29`

(`crates/contracts/phoenix-provider-contracts/Cargo.toml:20` enables only
`stream`, so it needs no change.)

**4. rcgen dev-dependency and iroh:**

```diff
--- a/crates/plugins/models/phoenix-models/Cargo.toml
+++ b/crates/plugins/models/phoenix-models/Cargo.toml
@@
-rcgen = { version = "0.14", default-features = false, features = ["pem", "aws_lc_rs"] }
-tokio-rustls = { version = "0.26", default-features = false, features = ["aws_lc_rs", "tls12"] }
+rcgen = { version = "0.14", default-features = false, features = ["pem", "ring"] }
+tokio-rustls = { version = "0.26", default-features = false, features = ["ring", "tls12"] }
```

```diff
--- a/crates/platform/runtime/phoenix-runtime/Cargo.toml
+++ b/crates/platform/runtime/phoenix-runtime/Cargo.toml
@@
-iroh = { version = "1", features = ["tls-aws-lc-rs"] }
+iroh = { version = "1", features = ["tls-ring"] }
```

**5. Startup provider selection** — the install lives in
`phoenix-utils`, not `serve.rs`; `serve.rs` only calls it:

```diff
--- a/crates/platform/runtime/phoenix-utils/src/rustls_provider/mod.rs
+++ b/crates/platform/runtime/phoenix-utils/src/rustls_provider/mod.rs
@@
-const REQUIRED_SIGNATURE_SCHEME: rustls::SignatureScheme =
-    rustls::SignatureScheme::ECDSA_NISTP521_SHA512;
+// ring verifies ECDSA P-256 and P-384, not P-521. Assert the strongest
+// scheme ring actually supports so this documents the real ceiling.
+const REQUIRED_SIGNATURE_SCHEME: rustls::SignatureScheme =
+    rustls::SignatureScheme::ECDSA_NISTP384_SHA384;
@@
-        if rustls::crypto::aws_lc_rs::default_provider()
+        if rustls::crypto::ring::default_provider()
             .install_default()
             .is_err()
         {
             return;
         }
 
         let Some(provider) = rustls::CryptoProvider::get_default() else {
-            panic!("aws-lc-rs rustls crypto provider should be installed");
+            panic!("ring rustls crypto provider should be installed");
         };
```

```diff
--- a/crates/hosts/phoenix-cli/src/server/serve.rs
+++ b/crates/hosts/phoenix-cli/src/server/serve.rs
@@ -221,8 +221,8 @@
     // Some networking clients (Phoenix Link relays, surreal over ws, HTTP
     // clients) use rustls from background tasks. Select the process crypto
-    // provider once up front so the first TLS connection cannot panic when
-    // both `ring` and `aws-lc-rs` are present in the dependency graph.
+    // provider once up front so the first TLS connection cannot panic.
+    // The workspace builds rustls with the ring provider only.
     phoenix_utils::rustls_provider::ensure_rustls_crypto_provider();
```

### Verification

```powershell
# 1. No aws-lc left in the graph (both commands must print nothing).
cargo tree -i aws-lc-sys
cargo tree -i aws-lc-rs

# 2. The workspace still checks.
cargo check -p phoenix-cli

# 3. TLS smoke test:
#    a. store over plain ws:    $env:PHOENIX_SURREAL_ENDPOINT = 'ws://127.0.0.1:8000'
#    b. store over TLS wss:     $env:PHOENIX_SURREAL_ENDPOINT = 'wss://<tls-terminated-host>:8000'
#       (run the same storage round-trip for both; the provider must install once)
#    c. one HTTPS provider call through `phoenix serve` against a real provider.
```

If `cargo tree -i aws-lc-sys` still shows an edge, it will name the dependent
crate; the remaining known candidates from the lock's reverse-dependency
analysis are `quinn-proto` (via a reqwest `http3` feature), `rcgen`,
`tokio-websockets`/`noq-proto` (via iroh) and `rustls-webpki`. Flip that
dependent's provider feature to its ring equivalent rather than adding an
exception.

### Risk

- **ECDSA P-521 certificates stop verifying.** ring does not implement
  P-521; the assertion above is lowered to P-384 on purpose. Any provider or
  relay that uses a P-521 certificate will fail the TLS handshake. If that is
  unacceptable, keep aws-lc-rs and skip W1.
- Any test binary that links a second provider (for example a dev-dependency
  that still enables aws-lc-rs) will panic at the first rustls use. The
  `cargo tree` check is the guard.

### Rollback

Revert the W1 diff (all files are manifest-only except the two Rust files).
`git checkout -- Cargo.toml crates/...` restores both providers; no data
migration is involved.

### Expected effect

`aws-lc-sys` (vendored C + CMake/NASM) disappears from the build; `ring`
stays. `rustls` itself is already shared. Cold-build savings are machine
dependent; BUILD_SPEED_MASTER_PLAN.md E9 attributed part of a 9.5-minute
stall to aws-lc-sys. Measure with the §6 protocol.

---

## W2: sccache (opt-in, current session only)

### Rationale

sccache 0.19.0 is installed at
`C:\Users\PREM KUMAR\.cargo\bin\sccache.exe`. It caches rustc outputs and
reuses them across target directories, branches and worktrees. It is
**opt-in** because this workspace previously hit a Windows 32,767-character
command-line overflow and server shutdowns under memory pressure
(`%USERPROFILE%\.cargo\config.toml`, `docs/BUILD_SPEED_MASTER_PLAN.md:125`).

### Exact patch

Implemented in this change: `powershell/build/Enable-Sccache.ps1`.

```powershell
# Dot-source so the wrapper applies to the current shell:
. .\powershell\build\Enable-Sccache.ps1

# Optional: cap the local cache for this session.
. .\powershell\build\Enable-Sccache.ps1 -CacheSize 20G

# Disable again:
Remove-Item Env:RUSTC_WRAPPER
```

The script only sets `$env:RUSTC_WRAPPER` (and optionally
`$env:SCCACHE_CACHE_SIZE`) in the calling process. It never writes machine or
user environment variables, and it prints `sccache --show-stats` so the cache
location and hit rate are visible.

Cache directory: `%LOCALAPPDATA%\Mozilla\sccache\cache` by default
(here `C:\Users\PREM KUMAR\AppData\Local\Mozilla\sccache\cache`), 10 GiB max.
Override with `SCCACHE_DIR`; resize with `SCCACHE_CACHE_SIZE`.

If sccache is not installed on another machine, the script prints:

```powershell
cargo install sccache --locked
# or
winget install Mozilla.sccache
```

### Verification

```powershell
# Parse gate for all PowerShell files.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Parse-All.Tests.ps1

# Behaviour in a throwaway shell (does not persist anywhere):
powershell.exe -NoProfile -Command ". .\powershell\build\Enable-Sccache.ps1; Get-ChildItem Env:RUSTC_WRAPPER"

# Real A/B: one cold build without the wrapper, one with it in a fresh target dir.
$env:CARGO_TARGET_DIR = 'C:/phx-w2-nocache'; cargo build -p phoenix-cli
. .\powershell\build\Enable-Sccache.ps1
$env:CARGO_TARGET_DIR = 'C:/phx-w2-cache';   cargo build -p phoenix-cli
```

### Risk

- The known Windows command-line overflow can abort a hub-crate compile with
  `os error 206`. If it does, remove `RUSTC_WRAPPER` and report the crate; do
  not change the project's linker or target-dir layout to work around it.
- The sccache server may shut down under memory pressure; cargo then prints a
  warning and compiles locally, which is slow but correct.
- sccache stores compiled objects; stale entries are keyed by compiler hash
  and flags, so a toolchain change invalidates them automatically.

### Rollback

`Remove-Item Env:RUSTC_WRAPPER` in the shell, or close the shell. Nothing is
persisted. To reclaim disk, `sccache --stop-server` and delete
`%LOCALAPPDATA%\Mozilla\sccache`.

### Expected effect

Large wins only when the same crates are rebuilt in a different target dir or
after `cargo clean`; near-zero once cargo's own fingerprints are warm. Treat
it as insurance for cold rebuilds, not as a default.

---

## W3: Feature-gate lopdf, rust_xlsxwriter and tree-sitter

### Rationale

These dependencies pull C parsers and large Rust code into every default
build even though they serve narrow tool paths. Each owning crate gets an
explicit feature and a default list; consumers opt in.

### Exact patch

**3a. `lopdf` (`phoenix-mcp`)** — already correctly gated, no manifest change
needed:

```toml
# crates/plugins/tools/phoenix-mcp/Cargo.toml
[features]
default = []
computer-controller = ["dep:lopdf", "dep:docx-rs", "dep:image", "dep:umya-spreadsheet"]
```

`src/servers/mod.rs:20-21` already guards `computercontroller` with
`#[cfg(feature = "computer-controller")]`. Keep it that way; verify no member
enables `bundled-mcp` (none does today, `rg bundled-mcp crates/` returns only
the definition).

Optional finer split if PDF and DOCX should be independent:

```diff
-computer-controller = ["dep:lopdf", "dep:docx-rs", "dep:image", "dep:umya-spreadsheet"]
+computer-controller = ["dep:docx-rs", "dep:image", "dep:umya-spreadsheet"]
+pdf = ["dep:lopdf"]
+document-tools = ["computer-controller", "pdf"]
```
(requires `#[cfg(feature = "pdf")] mod pdf_tool;` and cfg guards at the two
call sites in `computercontroller/mod.rs:26,734-757`).

**3b. `rust_xlsxwriter` (`phoenix-documents`)**:

```diff
--- a/crates/plugins/tools/phoenix-documents/Cargo.toml
+++ b/crates/plugins/tools/phoenix-documents/Cargo.toml
@@
+[features]
+# XLSX generation is the only consumer of rust_xlsxwriter.
+# Default stays on for behaviour compatibility; pass --no-default-features
+# (or a consumer opts out) to drop the crate from the build.
+default = ["xlsx"]
+xlsx = ["dep:rust_xlsxwriter"]
+
 [dependencies]
@@
 [dependencies.rust_xlsxwriter]
 version = "0.101"
 default-features = false
+optional = true
```

Source guard in `src/generate.rs`:

```diff
@@ fn generate
-        OutputFormat::Xlsx => write_xlsx(path, spec),
+        OutputFormat::Xlsx => {
+            #[cfg(feature = "xlsx")]
+            {
+                write_xlsx(path, spec)
+            }
+            #[cfg(not(feature = "xlsx"))]
+            {
+                Err(GenerateError::UnsupportedFormat)
+            }
+        }
@@
-fn write_xlsx(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
+#[cfg(feature = "xlsx")]
+fn write_xlsx(path: &Path, spec: &DocumentSpec) -> Result<(), GenerateError> {
```

Consumer (`phoenix-tools`) opts out unless XLSX output is wanted:

```diff
--- a/crates/plugins/tools/phoenix-tools/Cargo.toml
+++ b/crates/plugins/tools/phoenix-tools/Cargo.toml
@@
 [features]
 default = ["code-mode", "computer", "multimodal"]
+documents-xlsx = ["phoenix-documents/xlsx"]
@@
-phoenix-documents.workspace = true
+phoenix-documents = { workspace = true, default-features = false }
```

**3c. `tree-sitter` (`phoenix-codegraph` + `phoenix-graph-engine`)**:

```diff
--- a/crates/plugins/memory/phoenix-codegraph/Cargo.toml
+++ b/crates/plugins/memory/phoenix-codegraph/Cargo.toml
@@
+[features]
+default = ["tree-sitter"]
+tree-sitter = [
+    "dep:tree-sitter",
+    "dep:tree-sitter-rust",
+    "dep:tree-sitter-python",
+    "dep:tree-sitter-go",
+    "dep:tree-sitter-javascript",
+    "dep:tree-sitter-typescript",
+]
+
 [dependencies]
@@
 [dependencies.tree-sitter]
 version = "0.25"
 default-features = false
+optional = true
 # (same `optional = true` for the five grammar dependencies)
```

```diff
--- a/crates/plugins/memory/phoenix-codegraph/src/lib.rs
+++ b/crates/plugins/memory/phoenix-codegraph/src/lib.rs
@@
-pub mod codegraph;
+#[cfg(feature = "tree-sitter")]
+pub mod codegraph;
```

```diff
--- a/crates/plugins/memory/phoenix-graph-engine/Cargo.toml
+++ b/crates/plugins/memory/phoenix-graph-engine/Cargo.toml
@@
+[features]
+default = ["tree-sitter"]
+tree-sitter = ["phoenix-codegraph/tree-sitter"]
+
 [dependencies]
@@
-phoenix-codegraph.workspace = true
+phoenix-codegraph = { workspace = true, default-features = false }
@@
-# remove the six direct tree-sitter dependencies (lines 42-59): this crate
-# never names tree_sitter directly; phoenix-codegraph owns the parsers.
```

```diff
--- a/crates/plugins/memory/phoenix-graph-engine/src/lib.rs
+++ b/crates/plugins/memory/phoenix-graph-engine/src/lib.rs
@@
-pub use phoenix_codegraph::codegraph;
+#[cfg(feature = "tree-sitter")]
+pub use phoenix_codegraph::codegraph;
```

```diff
--- a/crates/plugins/memory/phoenix-graph-engine/src/codeintel/mod.rs
+++ b/crates/plugins/memory/phoenix-graph-engine/src/codeintel/mod.rs
@@
-pub mod code_graph;
+#[cfg(feature = "tree-sitter")]
+pub mod code_graph;
```

(`codeintel/code_graph.rs:3,124,289` uses `crate::codegraph`, so it must be
gated with the module.)

### Verification

```powershell
# Each opt-out build must succeed and the heavy crate must vanish.
cargo check -p phoenix-documents --no-default-features
cargo tree -p phoenix-documents --no-default-features -i rust_xlsxwriter   # empty

cargo check -p phoenix-codegraph --no-default-features
cargo tree -p phoenix-codegraph --no-default-features -i tree-sitter       # empty

cargo check -p phoenix-graph-engine --no-default-features
cargo tree -p phoenix-graph-engine --no-default-features -i tree-sitter     # empty

cargo tree -p phoenix-mcp -i lopdf                                          # empty

# Defaults must still build and behave exactly as before.
cargo check -p phoenix-documents -p phoenix-codegraph -p phoenix-graph-engine -p phoenix-mcp
cargo test  -p phoenix-documents -p phoenix-codegraph
```

### Risk

- Disabling XLSX or tree-sitter changes runtime behavior (unsupported output
  format, no code-graph extraction). Defaults stay on, so only explicit
  opt-outs are affected.
- `phoenix-graph-engine` re-exports `codegraph`; downstream code that names
  `phoenix_graph_engine::codegraph` stops compiling when the feature is off.
  `rg "graph_engine::codegraph|codegraph::" crates/` finds the consumers; the
  default-on list keeps them building.

### Rollback

Revert the per-crate manifest and source hunks. Features are additive, so
there is no state to migrate.

### Expected effect

A default build is unchanged. Opt-out builds skip the tree-sitter C grammars
(5 grammars + runtime), `rust_xlsxwriter`, and (if the finer split is applied)
`lopdf`. Minutes per cold build on this machine; measure per BUILD_SPEED
protocol.

---

## W4: Dev/test profile and `MODEL_COUNT` decoupling

### Rationale

Dependencies are built at `opt-level = 1` for dev/test, which buys runtime
speed that this agent's model-I/O-bound work cannot feel, while costing LLVM
passes on the largest graph. Separately, `MODEL_COUNT`/`PROVIDER_COUNT` are
compiled constants with no Rust consumer, yet changing a model count
regenerates a hub crate and recompiles most of the workspace.

### Exact patch

```diff
--- a/Cargo.toml
+++ b/Cargo.toml
@@ [profile.dev]
- debug = "line-tables-only"
+ debug = 0
@@ [profile.dev.package."*"]
 debug = false
-opt-level = 1
+opt-level = 0
+
+[profile.test]
+debug = 0
+opt-level = 0
+
+[profile.test.package."*"]
+debug = false
+opt-level = 0
```

Note: repo `.cargo/config.toml` already forces `debug = 0` for dev and test,
so the effective change is `opt-level 1 → 0` for dependencies. If config
precedence is ever doubted, check `cargo config get profile.dev.debug`.

**`MODEL_COUNT` decoupling note:** remove the two Rust constants from the
generator output while keeping the JS exports:

```diff
--- a/scripts/generate-model-rules.mjs
+++ b/scripts/generate-model-rules.mjs
@@
-    `pub const MODEL_COUNT: usize = ${counts.models};`,
-    `pub const PROVIDER_COUNT: usize = ${counts.providers};`,
```

```diff
--- a/crates/contracts/phoenix-model-config/src/rules_generated.rs
+++ b/crates/contracts/phoenix-model-config/src/rules_generated.rs
@@
-pub const MODEL_COUNT: usize = 8875;
-pub const PROVIDER_COUNT: usize = 232;
```

The runtime count already exists as `ResolvedCatalog::len()`; the compiled
counts are redundant (see `docs/superpowers/specs/2026-12-06-runtime-configuration-spec.md:129-133`
and `docs/consolidation/audits/config-read-inventory.md:62-73`). Keeping them
only in `scripts/lib/model-rules.generated.mjs` means a count-only change no
longer touches Rust.

### Verification

Two timed builds, separate target dirs, same toolchain and flags:

```powershell
# Before (current profile)
$env:CARGO_TARGET_DIR = 'C:/phx-w4-before'
Measure-Command { cargo build -p phoenix-cli } | Select-Object TotalMinutes

# After applying the patch
$env:CARGO_TARGET_DIR = 'C:/phx-w4-after'
Measure-Command { cargo build -p phoenix-cli } | Select-Object TotalMinutes

# MODEL_COUNT decoupling
rg MODEL_COUNT crates/          # only rules_generated.rs before; nothing after
node scripts/generate-model-rules.mjs
git diff --stat -- crates/       # must be empty after the patch
```

Also run the normal test suite for a touched hub crate before merging; the
profile change affects test build time, not test logic.

### Risk

- `opt-level = 0` for dependencies makes dev/test binaries slower at runtime.
  If the edit-test loop becomes slower overall, revert to `1`.
- Removing `MODEL_COUNT` breaks any external script that parses the Rust
  constant; `rg MODEL_COUNT` shows only docs and JS generators today, and the
  JS constant stays.
- Profile changes invalidate all fingerprints: do this when the shared queue
  is idle.

### Rollback

Revert the `Cargo.toml` profile block and restore the two generated lines by
re-running `node scripts/generate-model-rules.mjs`.

### Expected effect

Less LLVM time on every dependency in dev/test; the largest single lever is
the `opt-level` change. `MODEL_COUNT` decoupling removes a hub-crate rebuild
when only counts change. Measure both; adopt only on a win.

---

## Sequencing

1. **W2** (no rebuild, opt-in) and the docs commit.
2. **W1** when the queue is idle: biggest cold-build removal.
3. **W3** after W1, one sub-gate at a time (xlsx → tree-sitter → lopdf check).
4. **W4** last: it invalidates every fingerprint, so batch it with other
   profile decisions and measure once.

## References

- `docs/BUILD_SPEED_MASTER_PLAN.md` (measurement protocol §6, rejections §7)
- `docs/BUILD_OPT_RESULTS.md`, `docs/BUILD_TIME_ANALYSIS.md`
- `docs/superpowers/specs/2026-12-06-runtime-configuration-spec.md` (`MODEL_COUNT`)
- `docs/consolidation/audits/config-read-inventory.md`
- rustls 0.23.46, reqwest 0.12.28/0.13.5, rcgen 0.14.10, iroh 1.4.1 manifests
  as resolved in `Cargo.lock` on 2026-12-06.

---

## Measurement protocol (applied 2026-12-06)

> **Status:** the W1/W3/W4 manifests and source guards are applied but
> **uncommitted**; they wait for the shared Cargo queue. The W2-adjacent
> scripts (`Enable-Cranelift.ps1`, `Enable-Nextest.ps1`) are committed with
> this section. `Cargo.lock` is owned by the queue and was not edited by hand.
> Nothing below is a verified win until the queue runs it.

### Exact commands

```powershell
# 1. W1: provider removal. Both must print nothing for a full win.
cargo tree -i aws-lc-sys
cargo tree -i aws-lc-rs

# 2. Duplicate majors still in the graph (reqwest / image / lopdf / ...).
cargo tree -d

# 3. Build timing: cold, then warm, one job, same toolchain and flags.
$env:CARGO_TARGET_DIR = 'C:/phx-measure'
cargo build -p phoenix-cli --timings -j 1   # cold
cargo build -p phoenix-cli --timings -j 1   # warm no-op / incremental

# 4. Tests through nextest (powershell/build/Enable-Nextest.ps1 prints this).
cargo nextest run --workspace --no-fail-fast
```

`-j 1` keeps runs comparable: never mix job counts between the before and
after runs. `--timings` writes `target/cargo-timings/`; read the total and the
per-crate bars, not the wall clock alone.

### Keep-only-if-it-moves-the-number rule

Keep a workstream only when it moves at least one of: cold build, warm no-op,
one-line incremental, or link time (BUILD_SPEED_MASTER_PLAN.md §6), measured
with the same toolchain and flags. Otherwise revert it and record a null result
in `BUILD_OPT_RESULTS.md`.

### Build profiles

- **Desktop (default):** every feature default stays on, so behaviour is
  unchanged: `phoenix-documents` still writes XLSX, `phoenix-codegraph` and
  `phoenix-graph-engine` still parse with tree-sitter, and `phoenix-mcp` still
  builds its computer-controller tools only when that feature is requested.
- **Server / lean:** opt out per crate with
  `cargo build -p phoenix-documents --no-default-features`,
  `cargo build -p phoenix-codegraph --no-default-features`, and
  `cargo build -p phoenix-graph-engine --no-default-features`. This drops
  `rust_xlsxwriter` and the six tree-sitter crates from those subgraphs; XLSX
  output returns `GenerateError::UnsupportedFormat` and code-graph extraction
  is not compiled.

### Known W1 residuals (resolve before expecting `aws-lc-sys` to vanish)

- `surrealdb 4.0.1`'s `rustls` feature hard-enables `rustls/aws_lc_rs` in its
  non-wasm rustls dependency, and the workspace enables that feature at root
  `Cargo.toml` (`features = ["protocol-ws", "rustls"]`). Until wss support can
  drop it, `aws-lc-sys` stays in the graph.
- `phoenix-model-providers`' `rustls-tls` feature used to re-select aws-lc-rs
  on reqwest 0.13 (`reqwest13/rustls`, `rmcp/reqwest`); it now maps to
  `reqwest13/rustls-no-provider` + `rmcp/reqwest-tls-no-provider`, so the
  process provider (ring) is the only one selected there.

---

## Tier status (heavy-dependency lane, 2026-12-06)

Status after the heavy-dependency lane. Rust/manifest changes are
**uncommitted** and wait for the shared Cargo queue; only this document is
committed. No `cargo` command ran in this lane (shared `C:\phx-t` lock busy).

| # | Item | Verdict | Evidence | Verification |
|---|---|---|---|---|
| 1 | native-tls / OpenSSL removal | PARTIAL | Every direct reqwest 0.13 consumer sets `default-features = false` with `rustls-no-provider` (`phoenix-ai-utils`, `phoenix-ai-oauth`, `phoenix-ai-providers`, `phoenix-agent-ai`); `phoenix-models`/`phoenix-model-providers` `rustls-tls` now maps to `reqwest13/rustls-no-provider` + `rmcp/reqwest-tls-no-provider` (rmcp 3.9.0 defines it). Workspace reqwest 0.12 already uses `rustls-tls` (ring). `phoenix-model-providers/native-tls` stays as an explicit opt-in; nothing enables it by default. `C:\phx-t` fingerprints show no built `native-tls`/`hyper-tls`/`openssl-sys`, but `aws-lc-rs` remains forced by `surrealdb 4.0.1`'s `rustls` feature (`reqwest?/default-tls` → reqwest 0.13 `rustls` → `__rustls-aws-lc-rs`, plus `tonic?/tls-aws-lc`), which wss support needs. | `cargo tree -i openssl-sys; cargo tree -i native-tls; cargo tree -i aws-lc-rs` |
| 2 | tokio feature trim | DONE (no hunk) | Root `Cargo.toml:416` already lists exactly the used features: `fs` (`phoenix-durable-env/src/process.rs:155`), `process` (`phoenix-supervisor/src/process.rs:5`), `signal` (`phoenix-supervisor/src/lib.rs:33`), `time` (`phoenix-plugins/src/scope.rs:238`), `net` (`phoenix-api/src/server.rs:6`), `sync` (`phoenix-durable-storage/src/backend.rs:109`), `io-util` (`phoenix-agent-types-platform/src/platform/windows_pipe.rs:5`), `io-std` (`phoenix-cli/src/server/acp.rs:49`, `phoenix-mcp/src/server.rs:120`), plus `rt-multi-thread`/`macros` for `#[tokio::main]`/`#[tokio::test]`. Nothing removable. | `rg 'tokio::(fs\|process\|signal\|time\|net\|sync\|io)' crates/ --glob '*.rs' -o \| sort -u` |
| 3 | iroh feature gate | DONE | `phoenix-runtime` gains `[features] default = ["peer"]; peer = ["dep:iroh", "dep:iroh-relay"]`, both deps are `optional = true`, and `lib.rs:8` gates `pub mod roaming` with `#[cfg(feature = "peer")]`. `rg 'roaming::' crates/` has no consumer outside the module, so no further cfg guards were needed. Root `Cargo.toml:318` sets `phoenix-runtime` `default-features = false` for workspace consumers; the crate default stays on for direct consumers. | `cargo tree -i iroh` (empty for workspace builds); `cargo check -p phoenix-runtime` (default features, roaming tests) |
| 4 | windows major unify | PARTIAL | `phoenix-outbound-proxy` and `phoenix-vitals` moved `windows-sys 0.59` → `0.61`; every used symbol and signature was checked against the extracted `windows-sys-0.61.2` source (WinHttp/Foundation, Threading, Console). `phoenix-supervisor` still declares 0.59: compatible by inspection but left untouched (cross-lane crate, and `windows-sys 0.59` stays in the graph through `etcetera 0.10`, `fs-set-times 0.20`, `winx 0.36`, `xdg-home 1.3` regardless). `windows-sys 0.62` is not in the local registry cache (highest cached is 0.61.2), so the 0.62 major cannot be verified in this lane. | `cargo tree -d; cargo tree -i windows-sys` |
| 5 | reqwest-websocket | DONE | `phoenix-model-providers` moved `reqwest-websocket 0.4` → `0.6`; its consumer (`providers/live_transport_websocket.rs:9,44-49`) imports the `Upgrade` trait and upgrades a reqwest 0.13 `RequestBuilder`, while 0.4.4 exports no `Upgrade` (only `RequestBuilderExt`) and wraps reqwest 0.12. 0.6.0 is the newest release in the index cache; no newer 0.6-based release exists. `Message::Binary(Bytes)` still feeds `serde_json::from_slice(&bytes)` through deref and `Message::Close { .. }` keeps its struct shape. | `cargo check -p phoenix-model-providers --features live-websocket,rustls-tls` |

### Queue verification

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
cargo tree -i openssl-sys
cargo tree -i native-tls
cargo tree -i iroh
cargo tree -d
```

Expected: `iroh` is absent from workspace default builds (only
`cargo test -p phoenix-runtime` builds it); `openssl-sys`/`native-tls` are
absent on Windows; `aws-lc-rs` still appears through `surrealdb`.
