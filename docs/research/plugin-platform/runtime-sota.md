# Third-party plugin runtimes for Rust agent platforms — 2026 state of the art

**Prepared:** 2026-11-01
**Scope:** Phoenix (`C:\Users\PREM KUMAR\Videos\phoenix`) — Rust host, currently in-process `PhoenixPlugin` only.
**Question:** which ABI and which isolation boundary should carry untrusted third-party plugins?
**Method:** primary sources only where possible — the repo itself, release pages, API docs, security advisories. Every version number below was read from a source on 2026-11-01; inference is labelled as such.

Conventions: **[primary]** = code/docs/release notes from the owning project; **[official]** = project documentation;
**[issue]** = upstream tracker; **[inference]** = my reasoning, not a fact.

---

## 0. Grounding: what Phoenix actually has today

This matters because two of the seven questions are already partly answered by code in the tree.

| Fact | Evidence |
|---|---|
| In-process trait, lifecycle = manifest → validate_settings → activate → health_check → deactivate | `crates/kernel/phoenix-plugin-sdk/src/plugin.rs:38-56` — `pub trait PhoenixPlugin: Send + Sync`, `async fn activate(&self, context: PluginContext)` |
| Construction is separate and preflighted | `crates/kernel/phoenix-plugin-sdk/src/plugin.rs:59` — `pub trait PluginFactory` |
| SDK explicitly disclaims being a native ABI | `crates/kernel/phoenix-plugin-sdk/src/lib.rs:4` — "are not a stable native-library ABI and grant no operating-system isolation" |
| Manifest carries `api_version: u32` | `crates/kernel/phoenix-plugins/src/manifest.rs:28-31`, `crates/kernel/phoenix-plugin-sdk/src/manifest.rs:8` (`PLUGIN_API_VERSION: u32 = 1`) |
| Six known permission labels | `crates/kernel/phoenix-plugins/src/manifest.rs:34-41` — `tools.register`, `services.read`, `services.provide`, `network.egress`, `filesystem.read`, `filesystem.write` |
| Permissions are declarative only, not enforced as OS grants | `crates/kernel/phoenix-plugins/src/manifest.rs:85-90` — "validates these names but does not enforce them as OS sandbox grants" |
| **A cross-process host already exists** | `crates/kernel/phoenix-plugins/src/host.rs:14-19` — JSON-RPC 2.0 over stdio: `initialize` / `tools/list` / `tools/call`; `StdioTransport` at `host.rs:121`; child spawn at `host.rs:173-188`; `Drop` kills child at `host.rs:503` |
| It landed 2026-10-20 | commit `5f6baa6` "feat(plugins): the external plugin host, the catalog and the tool proxy" |
| Repo already forbids dylibs as a general boundary | `docs/PLUGIN_SYSTEM_RESEARCH.md:29` — "Do not use `libloading`/native dylibs as a general-purpose plugin boundary" |
| Phase 4 is literally this document's question | `docs/PLUGIN_SYSTEM_RESEARCH.md:57` — "choose one versioned WASM ABI (evaluate Extism versus direct Wasmtime)" |

**Doc/code conflict, stated rather than reconciled.** `docs/PLUGIN_SYSTEM_RESEARCH.md` (dated 2026-10-18) says there is
"no external plugin directory loader, signature/allowlist manager, hot reload, UI manager, WASM runtime, cross-process
plugin protocol". The process protocol was committed on 2026-10-20 (two days later), so that sentence is stale for
"cross-process plugin protocol" and probably for the directory loader. The code is the higher-tier evidence here; the
research doc describes intent as of its own date.

**Consequence for the decision.** This is not "wasm or process". A JSON-RPC/stdio process boundary is already shipping
in-tree. The real decision is which boundary carries *untrusted third-party* code, and whether the process boundary is
enough. It is not — see §5.

---

## 1. Wasmtime, the Component Model and WIT in 2026

**Short answer:** yes, WIT + the Component Model is production-usable as a host–guest plugin ABI, and it is the only
option here that is both typed and capability-bound. It is *not* a ratified standard yet, and it is not uniform across
toolchains: WASI 0.2 is what most non-Rust toolchains target, WASI 0.3 is current for Wasmtime and Rust.

### Versions (verified 2026-11-01)

| Thing | Value | Source |
|---|---|---|
| Current stable Wasmtime | **48.0.2**, released 2026-09-10 | GitHub release list, `v48.0.2` |
| Next | 49.0.0-rc.1 tagged, "Unreleased" | same page |
| 48.0.1 | 2026-08-24 | same page |
| 48.0.0 | 2026-08-20 | same page |
| `wasmtime` crate on crates.io | API reported `max_version: 41.0.3` (published 2026-02-04) | `crates.io/api/v1/crates/wasmtime` |
| `docs.rs/wasmtime/latest` | served **38.0.4** at time of access | docs.rs crate banner |

Those three disagree. The GitHub release page is authoritative for *existence* of releases; crates.io and docs.rs were
serving a stale index during this run. **Pin `wasmtime = "48"` and verify with `cargo search`/`cargo add` locally
rather than trusting a single index.**

### Wasmtime 48.0.0 release notes — selected, load-bearing items [primary]

- "initial implementation of the component model fixed-length-lists feature"
- "`bindgen!` macro now has an `include_component_type` option to generate a `COMPONENT_TYPE` constant"
- "`wasmtime-wasi` crate's default configuration now denies creation of TCP/UDP sockets by default"
- "Permissions for `wasi-filesystem` … simplified to either read-write or read-only for a directory"
- "Host-implemented traits in `wasmtime-wasi-http` are now the same across wasip2/wasip3"
- "Synchronous cancellation of streams/futures/subtasks now traps if the waitable was already in a waitable set"
- "Wasmtime now supports configurable fuel costs for variable-length wasm opcodes"
- requires Rust 1.95.0 to build

### WASI status [official]

`wasi.dev/releases` gives the release table directly:

| Release | Status (verbatim) | Description |
|---|---|---|
| WASI 0.3 | **"Stable, current"** | "Native async support with `async func`, `stream<T>`, and `future<T>`" |
| WASI 0.2 | **"Stable, superseded by 0.3"** | "Component Model foundation with WIT interfaces, composability, and cross-language interoperability" |
| WASI 0.1 | Legacy | "POSIX-inspired module API with broad runtime support" |

Same page, decisive for toolchain choice:
- "**Wasmtime 46 and later runs 0.3 components by default**"
- "Rust has 0.3 bindings in the `wasip3` crate"
- "jco ships an experimental 0.3 shim for Node.js"
- "**Most other toolchains still target WASI 0.2.**"
- "Runtimes with 0.3 support … also run WASI 0.2 components, so starting on 0.2 does not close off 0.3 later."

Component Model features adopted per WASI version (same page): 0.3.0 requires `async` lift/lower + `future` + `stream`;
0.3.1 adds `map<K,V>` and `implements`/`external-id` annotations, adopted **August 6, 2026**.

### How "production-ready" should be stated

Three separate claims, three different confidence levels:

1. **Implemented and stable in Wasmtime** — high confidence. Component Model is a default-on crate feature in the
   `wasmtime` manifest (`component-model`, `component-model-async` in the default feature set), and `wasmtime::component`
   is documented as a first-class half of the API.
2. **Stable as a WASI contract** — high confidence. The WASI subgroup labels 0.2 and 0.3 "Stable".
3. **Ratified as a standard** — *no*. `wasi.dev/releases` says every WASI API is still a **Phase 3 proposal**, "Phases 4
   and 5 … are where a feature is finished and standardized … not yet defined, so no proposals have entered them", and
   "A WASI 1.0 release would follow full standardization". The Component Model spec itself remains a Community Group
   work item, not a W3C Recommendation.

So: **normative enough to build on, not frozen.** Treat the WIT package as *your* versioned contract
(`phoenix:plugin@1.0.0`) rather than assuming the upstream surface will not move.

### What the Component Model gives you that core modules do not [official]

From the Component Model book, "Why the Component Model?":

- **Core modules are restricted to `i32`/`i64`/`f32`/`f64`.** Strings/records/lists are passed as
  `func(offset: i32, length: i32) -> [i32, i32]` plus an exported memory and a naming convention. Verbatim:
  "there is nothing in the type system to prevent the returned length from being confused with the returned offset,
  since both are integers."
- **WIT + Canonical ABI** replace that: "Interfaces are expressed in a separate language called WebAssembly Interface
  Types (WIT)… The bit-level representations of types are specified by the Canonical ABI… Together, interfaces and the
  Canonical ABI achieve the goal of clearly defining and enforcing the low-level calling contract."
- **Components cannot export a memory.** Verbatim: "unlike core modules, a component may not export a memory and thus it
  cannot indirectly communicate to others by writing to its memory and having others read from that memory." This is a
  real security property: no shared-memory side channel between plugins and host.
- **Static analysis of the graph**: "to verify that a component containing business logic has no access to a component
  containing personally identifiable information." You can compute a plugin's authority from its WIT imports before
  instantiating it — which is exactly what Phoenix's manifest permissions currently only *declare*.
- **Resource handles**: `wasmtime::component::Resource` is listed as a first-class store-connected type alongside
  `Table`/`Global`/`Memory` ("`Table`, `Global`, `Memory`, `component::Resource`"). Handles are store-owned indices, not
  guest-forgeable pointers — the guest cannot name a host object it was not given.

Those five together are the answer to "why not just core wasm": typed interfaces, no shared memory, statically auditable
imports, unforgeable handles.

### Real-world confirmation

Zed ships this exact shape for third-party extensions: extensions are a Git repo with `extension.toml` containing
`schema_version = 1`, the procedural part is Rust with `crate-type = ["cdylib"]` and `zed_extension_api = "0.1.0"`,
implementing `impl zed::Extension` and `zed::register_extension!(MyExtension)`, compiled to **`wasm32-wasip2`**.
That is a Rust host + Rust plugin authors + versioned trait SDK + WASI p2 — structurally the same problem Phoenix has.

---

## 2. Resource limiting and cancellation: what is actually enforceable

**Short answer:** memory and CPU are enforceable, but only if you configure three independent mechanisms, and even then
two holes remain: host-side work performed on the guest's behalf, and blocking host calls. Neither fuel nor epoch bounds
those.

### The three mechanisms

**Fuel — deterministic CPU accounting.** `Config::consume_fuel` [official]:
- "By default this option is `false`."
- "a `Store` starts with no fuel, so if you enable this option you'll have to be sure to pour some fuel into `Store`
  before executing some code."
- Deterministic: same call + same state ⇒ same trap. Costs instrumentation: per docs, epoch is "up to 2-3x" faster
  because fuel "maintains a precise instruction count, frequently checking this count against the remaining fuel".
- 48.0.0 added "configurable fuel costs for variable-length wasm opcodes" and `OperatorCost::variable`
  (per-byte/per-element/per-page), which matters because `memory.copy` cost should scale with bytes.

**Epoch interruption — wall-clock preemption.** `Config::epoch_interruption` [official]:
- "An initial deadline must be set before executing code by calling `Store::set_epoch_deadline`. **If this deadline is
  not configured then wasm will immediately trap.**"
- Requires a host thread calling `Engine::increment_epoch` on a timer; the guest cannot avoid the check.
- Verbatim on malicious guests: "Epochs are designed to handle malicious WebAssembly guests – the deadline check cannot
  be avoided by WebAssembly code."

  **But immediately after, the documented hole:** "bulk-data-transfer instructions, such as `memory.copy`, only check the
  epoch **once at the start** of the operation… a guest using a 64-bit linear memory with a 128GiB size could issue a
  128GiB `memory.copy` which would have no preemption within the instruction itself. Hosts which need strict time limits
  for guests right now are recommended to ensure that the store's allocated heap size (linear memory + GC heap) are
  bounded with a `ResourceLimiter`."

  So epoch alone does not give you a hard time bound; epoch + a hard memory cap does, because it bounds the largest
  possible copy.

- Also verbatim: "Epochs (and fuel) do not assist in handling WebAssembly code blocked in a call to the host. For
  example if the WebAssembly function calls `wasi:io/poll.poll` to sleep epochs will not assist in waking this up."
  The documented remedy is the `async` WASI variants plus `tokio::time::timeout` on the whole call.

**Memory — `StoreLimits` / `ResourceLimiter`.** Fields [official, docs.rs]:
`memory_size(limit)` — "maximum number of bytes a linear memory can grow to… applied to each linear memory individually";
`table_elements(limit)`; `instances(limit)` default 10,000; `tables(limit)` default 10,000; `memories(limit)` default
10,000; `trap_on_grow_failure(bool)`.
Defaults that bite: "By default, linear memory will not be limited" and "By default, table elements will not be limited."
Configure `memory_size` explicitly or you have no memory bound at all.

**Stack.** `Config::max_wasm_stack`, default 512 KiB. Documented caveat: "this knob only limits the stack space consumed
by wasm code… **it does not ensure that this much stack space is available on the calling thread stack. Exhausting the
thread stack typically leads to an abort of the process.**" A host function that recurses deeply aborts the host, not the
guest.

### What is NOT enforceable

| Not enforceable | Evidence | Consequence for Phoenix |
|---|---|---|
| **Host memory allocated on the guest's behalf.** Guest says "here are N bytes", host copies them. | CVE-2026-115391 / GHSA-x84v-gj2h-g759, published 2026-08-20, CVSS 6.9: "the host would buffer a guest-specified-length buffer on the host without limit… The size of this copy is not limited beyond the valid limits of the guest's linear memory." Affects 46.0.0–46.0.2, 47.0.0–47.0.3; fixed 46.0.3 / 47.0.4. | Your `memory_size` cap bounds the *guest* heap, not yours. Bound every host-side buffer, per-call output size, and chunked stream read in *your* code. |
| **Time spent inside host functions** | "Epochs (and fuel) do not assist… blocked in a call to the host" | Every host capability must be `async` + individually timeout-bounded. |
| **Wall-clock time without a ticking thread** | epoch requires `increment_epoch` from outside | You need a supervision task per engine, not per call. |
| **Preemption inside one bulk instruction** | `memory.copy` checks epoch once | Cap linear memory so the worst-case copy is small. |
| **Host stack depth** | `max_wasm_stack` caveat above | Don't call guest→host→guest recursively without a depth counter. |
| **CPU side channels (Spectre)** | Wasmtime security doc: mitigations for `call_indirect` and `br_table`, "Mitigating Spectre continues to be a subject of ongoing research" | Do not co-locate a secret-holding plugin with an untrusted one in one process if that's in your threat model. |
| **Escape via WASI implementation bugs** | see §4 | Version currency is a *security control*, not housekeeping. |

**Practical recipe** (defensible, not novel): per-plugin `Store`; `StoreLimits { memory_size: N, table_elements: M }`;
either fuel (if you need determinism/auditability of cost) *or* epoch + a 100 ms-class timer thread (if you need
throughput); `tokio::time::timeout` around the whole invocation; explicit cap on bytes copied out of the guest; and a
`ResourceLimiter` that also counts host-side buffers.

---

## 3. Extism vs direct Wasmtime

**Short answer:** Extism buys you two weeks and sells you your ABI and your runtime currency. For a *plugin SDK you
intend third parties to target*, that is the wrong trade. It is a reasonable choice for embedding a small number of
first-party wasm functions.

### What Extism is [primary: repo README]

- "a lightweight framework for building with WebAssembly… running Wasm code on servers, the edge, CLIs, IoT, browsers".
- Explicitly targets this use case: "You want to be able to execute arbitrary, untrusted code from your users? Extism
  makes this safe and practical to do."
- "adds some extra utilities on top of standard Wasm runtimes. For example, we support persistent memory/module-scope
  variables, **secure & host-controlled HTTP without WASI**, runtime limiters & timers, simpler host function linking".
- Architecture is **its own ABI, not the Component Model**: hosts instantiate "the Extism kernel as a Wasm module then
  map its exports as imports to the Plug-in"; plugins must be built with a PDK so the ABI shim is compiled in.
- Typed bindings come from **XTP Bindgen**, an "OpenAPI-inspired IDL" generating PDK bindings — a separate schema
  ecosystem from WIT, generating JSON/bytes-shaped calls rather than canonical-ABI typed functions.

### Coverage [primary: README tables]

- **15 host SDKs**: Rust, JS (Web/Node/Deno/Bun), Elixir, Go, Haskell, Java, .NET (C#/F#), OCaml, Perl, PHP, Python,
  Ruby, Zig, C, C++.
- **10 PDKs**: Rust, JS, Python, Go, Haskell, AssemblyScript, .NET, C, C++, Zig.
- **8 release targets**: aarch64/x86_64 × apple-darwin/linux-gnu/linux-musl + x86_64-pc-windows-gnu/msvc.
- License BSD-3-Clause; 5,701 stars; 51 open issues; **not archived**, last push 2026-07-16.

### Versions and the 2025/2026 status question

| Release | Date | Note |
|---|---|---|
| v1.13.0 | 2025-11-25 | wasmtime with exceptions support |
| v1.20.0 | 2026-03-19 | pool thread-safety fix; `UserData` must be thread-safe in pools |
| v1.21.0 | 2026-03-26 | "Upgrade wasmtime to v41" |
| **v1.30.0** | **2026-06-04** | **"Upgrade wasmtime to v43"** — latest stable |
| Development Build | 2026-07-16 | pre-release, CI publish fix |

Note the version jump 1.21 → 1.30 with no 1.22–1.29; releases are irregular, roughly quarterly-to-half-yearly.

**Answering "any 2025/2026 change in status":** no archival, no maintainer handoff, no deprecation notice found. The
project is alive but *slow relative to its runtime*. `crates.io` showed 1.21.0 while GitHub had 1.30.0, so cite the
release page, not the index.

### The disqualifying detail (for a sandbox boundary)

The two Wasmtime advisories of **2026-08-20** (CVE-2026-115392, CVSS 8.8 filesystem escape; CVE-2026-115391, CVSS 6.9
unbounded host allocation) affect `<= 36.0.13`, `37.0.0–46.0.2`, `47.0.0–47.0.3`. Extism v1.30.0 pins **wasmtime 43**,
which falls inside the affected range, and there is **no Extism release after 2026-08-20**.

- **Verified:** v1.30.0 bundles wasmtime 43; no release after the advisory date; affected ranges above.
- **Unverified:** whether Extism backported the cap-std fix downstream, or whether a consumer can simply bump the
  `wasmtime-*` crates in their own lockfile (plausible for the Rust SDK, not for the prebuilt `libextism` binaries in
  the release assets). I did not audit Extism's Cargo.lock.
- **Inference:** for a boundary whose whole job is containing hostile code, "the sandbox engine is one to five minor
  versions behind on two 2026 CVEs, with no rebuild published" is a risk you must actively manage, not a footnote.

### Effort and tradeoff

| Dimension | Direct Wasmtime | Extism |
|---|---|---|
| ABI ownership | Yours (WIT), versioned by you | Extism's; typed layer via XTP schema, not WIT |
| Typed interfaces | WIT + Canonical ABI, `bindgen!` generates Rust | JSON/bytes over kernel ABI; bindings generated from a different IDL |
| Resource handles | `component::Resource`, store-owned | Not in the ABI; pass ids yourself |
| Capability analysis | Compute imports from the component type | Kernel-mediated calls; authority is what host functions you register |
| Time to first plugin | Higher: WIT world, bindgen, `wasm32-wasip2` toolchain, host function impls | Lower: instantiate, call by name, HTTP/vars/timers provided |
| Runtime currency | You control the `wasmtime` version | You inherit Extism's |
| Language SDK breadth | Rust first-class; others via their WIT toolchains | 15 hosts / 10 PDKs, best in class |
| Dependency weight | `wasmtime` + `wasmtime-wasi` | those, plus `extism` |
| Plugin artifact | Component (`.wasm`, `0x1000d` magic) | Core module + PDK shim |

**Judgement [inference]:** Extism's advantage is real but front-loaded — it saves the WIT/bindgen/PDK-template work.
Its cost is permanent: your plugin ABI is a third party's, your sandbox engine's patch level is a third party's, and the
typed-interface layer is a schema language with no static authority analysis. For a platform whose stated goal is
"untrusted third-party plugins", owning the ABI is the point.

---

## 4. WASI capability security: preopens, filesystem, network

**Short answer:** WASI is capability-based by construction — no ambient authority, filesystem only through preopened
directory handles, network denied by default in current Wasmtime. The real risks are implementation bugs in the path
layer (one 2026 CVE, CVSS 8.8) and over-granting at configuration time.

### The model [official]

`wasi.dev`: "WASI applications run in a **capability-based** sandbox: a Wasm module or component **starts with no ambient
authority** and can only do what the host explicitly grants."

Wasmtime security doc: "Wasmtime implements the WASI APIs for filesystem access, which follow a capability-based security
model, which ensures that applications can only access files and directories they've been given access to."

Core-wasm guarantees the same page lists: inaccessible callstack, pointers are offsets into linear memory with bounds
checks, control transfers type-checked, "**All interaction with the outside world is done through imports and exports.
There is no raw access to system calls or other forms of I/O**", no undefined behavior. Plus defense-in-depth: 2 GiB
guard region before linear memories, guard pages on native stacks, zeroing of instance memory after use.

### Preopened directories [official: `WasiCtxBuilder`]

- Default: "**no preopens**" — "By default WebAssembly does not have access to the filesystem because there are no
  preopened directories. All filesystem operations, such as opening a file, are done through a preexisting handle."
- `preopened_dir(host_path, guest_path, DirPerms, FilePerms)`: "WASI will also prevent access outside of files provided
  here. For example `..` can't be used to traverse up from the `host_path` provided here to the containing directory."
- Per-directory rights: `DirPerms::READ` / `FilePerms::READ` for read-only mounts; 48.0.0 simplified `wasi-filesystem`
  permissions to "either read-write or read-only for a directory".
- `guest_path` is independent of `host_path`, so the guest's namespace need not leak host layout.

### Network [official: `WasiCtxBuilder`]

Defaults, verbatim: "TCP/UDP are allowed but all addresses are denied by default" and "`wasi:sockets/ip-name-lookup` is
denied by default." Controls: `socket_addr_check(|addr| bool)` — "called for each socket address that is used";
`allow_ip_name_lookup()` (opt-in); `allow_tcp()` / `allow_udp()` (can blanket-disable); and `inherit_network()` which is
the "give the guest the host's network" escape hatch — **do not call it for third-party plugins.**

48.0.0 tightened further: "The `wasmtime-wasi` crate's default configuration now denies creation of TCP/UDP sockets by
default."

Also worth knowing: `max_random_bytes` defaults to 64M with the rationale "protects the host implementation from memory
exhaustion from untrusted guest input" — evidence that the WASI layer itself is designed around hostile callers.

### Known escape / abuse considerations

1. **CVE-2026-115392 — full filesystem sandbox escape via trailing slashes (CVSS 8.8, 2026-08-20).** Advisory text:
   "Wasmtime's filesystem implementation provided in the `wasmtime-wasi` crate contained a bug which allowed guests to
   escape their filesystem sandbox and read/write external files and directories. Guests provided write-access to any
   directory within their sandbox could then access any directory or file on the filesystem the host process could
   access… **This bug is a full filesystem sandbox escape for guests.**" Root cause was upstream in `cap-std`
   (GHSA-hp8f-xmx4-4qrg): "when dealing with symlinks a trailing slash could be used in specific circumstances to escape
   the filesystem sandbox."
   - Affected: `<=24.0.12`, `25.0.0–36.0.13`, `37.0.0–46.0.2`, `47.0.0–47.0.3`. Patched: 24.0.13, 36.0.14, 46.0.3, 47.0.4.
   - "The release 48.0.0 and after is not affected."
   - **Platform nuance that matters for a desktop app:** "This specific bug within cap-std does not affect users using a
     Linux kernel after 5.6 with the `openat2` syscall… cap-std uses the `RESOLVE_BENEATH` flag which is not affected.
     **Users on macOS or older Linux kernels, however, are affected**." Windows is not discussed in the advisory.
   - 48.0.2 additionally vendored `cap-primitives` into Wasmtime, and 36.0.15 vendored cap-std into `wasmtime-wasi`.
2. **TOCTOU on the host side of a preopen.** The capability is a directory *handle*, which is the right design, but any
   path you accept from the plugin and then resolve *in your own host code* is outside that protection. Don't re-open
   plugin-supplied paths with `std::fs`.
3. **Over-granting.** `inherit_network()`, `inherit_env()`, `inherit_stdout()`, and `DirPerms::all()` on `$HOME` each
   silently convert a sandbox into a formality. Grant the narrowest `guest_path` per plugin.
4. **Ambient authority through host functions.** Every function you register in the `Linker` is authority. A host
   function that shells out or reads an arbitrary path re-introduces everything WASI just removed.
5. **Terminal escape injection** — relevant because Phoenix has a TUI. Wasmtime's security doc: untrusted output "may
   emit ANSI-style escape sequences… can have side effects including writing to files, executing commands, injecting
   text into the stream as if the user had typed it". Wasmtime now "filters writes to output streams when they are
   connected to a terminal". If you render plugin output in your own TUI, you own this filtering.

**Net:** the capability model is sound and the escape that happened was a path-resolution bug, not a model failure. The
operational conclusion is that **your sandbox's security is a function of your upgrade cadence** — which is precisely the
argument against inheriting a framework's pinned runtime (§3).

---

## 5. Out-of-process instead of / besides wasm

**Short answer:** the established pattern for "plugin code that must not take down the host" is a child process
speaking JSON-RPC or gRPC over a local socket, and it is what LSP, MCP, go-plugin, VS Code and (for native helpers)
Zed all do. It gives crash and memory isolation but **not** capability confinement. Its cost is per-call IPC plus
serialization, which every shipping system surveyed here has judged acceptable.

### Protocols in use

**LSP — JSON-RPC over stdio.** "A language server runs as a separate process and development tools communicate with the
server using the language protocol over JSON-RPC." Capabilities are negotiated at initialize; the transport is
newline-delimited JSON-RPC on stdin/stdout.

**MCP — JSON-RPC, two standard transports** (spec rev `2025-06-18`): "1. stdio, communication over standard in and
standard out 2. Streamable HTTP". For stdio: "The client launches the MCP server as a subprocess… Messages are
delimited by newlines, and MUST NOT contain embedded newlines… The server MUST NOT write anything to its `stdout` that is
not a valid MCP message." The spec also carries a **security warning** for the HTTP transport: validate `Origin` to
prevent DNS rebinding, bind `127.0.0.1` not `0.0.0.0`, authenticate — "Without these protections, attackers could use DNS
rebinding to interact with local MCP servers from remote websites."

**HashiCorp go-plugin — net/rpc or gRPC over a local connection.** "works by launching subprocesses and communicating
over RPC (using standard `net/rpc` or gRPC)"; yamux multiplexes net/rpc, HTTP/2 multiplexes gRPC. Features that map
directly onto Phoenix's gaps: protocol versioning ("can be incremented to invalidate any previous plugins"), checksum
verification + TLS, bidirectional callbacks, log mirroring, TTY preservation, and **"Host upgrade while a plugin is
running"** via `ReattachConfig`. Explicit scope limit: "currently only designed to work over a local reliable network."

**VS Code — a separate Node.js extension host.** "local – A Node.js extension host running locally, on the same machine
as the user interface." Stated purpose: "misbehaving extensions should not impact the user experience. The Extension
Host in VS Code prevents extensions from: Impacting startup performance, Slowing down UI operations, Modifying the UI."

**Zed — the counter-example.** Zed's *own* extensions are wasm (`wasm32-wasip2`), but language servers/debuggers that
extensions *launch* are separate processes. So a mature Rust editor uses **both** boundaries for different trust levels
— which is the same conclusion this document reaches.

**Cap'n Proto** — RPC with a capability-based object model; technically the best fit for "capabilities over IPC", but I
found no shipping agent/editor plugin system using it as its plugin protocol in this survey. Mark as **unverified as an
industry pattern**; it remains a defensible engineering choice if you want capability-passing across the process
boundary rather than a flat method table.

### Crash isolation and performance tradeoff

go-plugin states the isolation benefit plainly: "**Plugins can't crash your host process: A panic in a plugin doesn't
panic the plugin user.**" And states the cost plainly: "Shared libraries have one major advantage over our system which
is much higher performance. In real world scenarios across our various tools, **we've never required any more
performance out of our plugin system** and it has seen very high throughput."

That is the honest shape of the tradeoff:

| | In-process dylib | Child process | Wasm component |
|---|---|---|---|
| Crash containment | none | full (separate address space) | full (trap kills instance, not host) |
| Memory containment | none | full (OS) | bounded by `StoreLimits` |
| Capability confinement | none | **none** — full user authority unless you add OS sandboxing | strong (imports + preopens) |
| Per-call overhead | ~0 | IPC + serialize/de-serialize + syscalls | function call + canonical ABI copy |
| Cold start | dlopen | fork/exec + runtime init (tens of ms) | compile or deserialize `.cwasm` (ms) |
| Cross-language | C ABI only | anything | anything with a WIT toolchain |
| Hot upgrade | unsafe (§7) | kill + respawn (or reattach) | drop `Store`, instantiate new component |

Key asymmetry: **a child process is isolation without confinement.** It cannot read your heap, but it has the same
filesystem and network authority as your user account. If the plugin is genuinely untrusted, the process boundary must be
*combined* with an OS sandbox (seccomp/landlock/bwrap/AppContainer) to mean anything — which is a per-platform
engineering project, not a library call.

**Relevance to Phoenix:** `crates/kernel/phoenix-plugins/src/host.rs` already implements the stdio half of this (spawn, JSON-RPC
framing, `tools/list`/`tools/call`, kill-on-drop, process-tree tracking). That is the right home for *native* plugins that
need real system access; it is not a sufficient boundary for hostile code.

---

## 6. Plugin supply chain: signing and verification

**Short answer:** for an offline-first desktop app, **Ed25519 detached signatures over a pinned public key** (minisign
format, or the `ed25519-dalek` crate directly) is the realistic choice. sigstore/cosign keyless is excellent for
CI-published artifacts and *can* verify offline via the new bundle format, but its trust root and signing flow assume
connectivity and an OIDC identity.

### The three options

**1. sigstore / cosign keyless** [official: docs.sigstore.dev]

- Signing binds an OIDC identity (GitHub/Google/Microsoft/GitLab) to an ephemeral key, records the event in Rekor, and
  the certificate chains to Fulcio.
- Verification is identity-based, not key-based:
  `cosign verify-blob <file> --bundle artifact.sigstore.json --certificate-identity=name@example.com --certificate-oidc-issuer=https://accounts.example.com`
- **Offline capability:** "There's a new bundle format using bundle protobuf-specs that has a number of advantages over
  the previous bundle format: **it supports offline verification**, and includes additional information (like signed
  timestamps and attestations) in a single file." So offline verification is real — you ship the `.sigstore.json` beside
  the plugin and verify with no network.
- Costs: signing requires network + OIDC (so third-party plugin authors must have a sigstore identity — GitHub Actions
  gives them one for free); verification embeds a Fulcio/Rekor trust root you must keep current; the toolchain is Go
  binaries + bundle plumbing; and "who signed this" becomes "which OIDC identity", which is a different UX from "which
  publisher key".

**2. minisign** [official: jedisct1.github.io/minisign]

- "a dead simple tool to sign files and verify signatures… portable, lightweight, and uses the highly secure Ed25519
  public-key signature system."
- Format is text and diffable:
  `untrusted comment: …` / `base64(alg || key_id || signature)` / `trusted_comment: …` / `base64(global_signature)`.
- Default is pre-hashed: `ed25519(Blake2b-512(file data))`, so signing a 40 MB plugin doesn't need 40 MB of RAM;
  `-H` rejects legacy non-prehashed signatures. "New implementations must use the hashed signature format."
- **The feature that matters here:** trusted comments. "Trusted comments can be used to add instructions or
  application-specific metadata such as the intended file name, timestamps, resource identifiers, or version numbers
  **to prevent downgrade attacks**." They are covered by the global signature, so a plugin id + version + sha256 can be
  bound into the signature itself rather than trusted from the manifest.
- Verification with a pinned key needs no network at all: `minisign -Vm plugin.wasm -P <base64 pubkey>`.

**3. Ed25519 detached signature in-process** (`ed25519-dalek`)

- No external binary, no subprocess, no format zoo: verify `sig` over `sha256(artifact)` against a compiled-in public
  key. Smallest dependency surface, easiest to make deterministic and testable.
- You own the wire format (JSON sidecar or a header), the key rotation story, and the metadata binding — which is
  exactly what minisign's trusted comment already solved.

### Which is realistic for offline-first desktop

| Requirement | cosign keyless | minisign | ed25519-dalek |
|---|---|---|---|
| Verify with no network | yes, with bundle | yes | yes |
| Sign with no network | **no** (OIDC) | yes | yes |
| Third-party author can sign without an account | no | yes | yes |
| Revocation / transparency | Rekor + identity | key rotation only | key rotation only |
| Runtime dependency in a Rust host | cosign binary or `sigstore` crates | `minisign-verify`-class crate or binary | one crate |
| Binds metadata (id/version) to signature | via attestation | **trusted comment** | you design it |
| Failure mode | stale trust root / clock | key compromise | key compromise |

**Recommendation:** sign with **Ed25519 over a digest, in minisign's file format, verified against a public key compiled
into the host** — that gives you offline verify, offline sign, a trusted comment for `id`/`version`/`sha256`
(downgrade resistance), and a format other tools can inspect. If/when you publish a first-party registry through CI,
*additionally* attach a cosign bundle; it is additive and costs the client nothing at verify time. Do not make keyless
the only path: it makes "publish a plugin" contingent on an OIDC account, which is a adoption tax on exactly the
third-party authors you are trying to attract.

Illustrative verification shape (not production code):

```toml
# phoenix-plugin.json — signature sidecar reference
[signature]
scheme = "minisign-ed25519"
key_id = "A1B2C3D4E5F60718"          # matches the 8-byte key_id in minisign.pub
file   = "plugin.wasm.minisig"
```

```
untrusted comment: signature from phoenix plugin key
base64(ED || key_id || ed25519(blake2b512(plugin.wasm)))
trusted_comment: phoenix id=acme.search version=1.4.2 sha256=9f2c… api=1
base64(ed25519(signature || trusted_comment))
```

---

## 7. Hot reload / upgrade of native plugins

**Short answer:** unloading a native Rust `cdylib` and loading a new one is not a supported operation, and the reason is
structural, not a missing flag. Safe upgrade = replace the *whole isolation unit*: a new wasm `Store`+instance, or a new
process. For in-process data, swap the registry entry atomically and let in-flight calls drain.

### Why `dlclose` on a Rust cdylib is unsafe

1. **TLS destructors keep the library alive.** rust-lang/rust#59629, "Thread locals keep Rust shared library from
   unloading `dlclose`" — **open since 2019-04-02**, still open. Reporter: "each version of the plugin isn't unloaded
   correctly, if the plugin uses TLS destructors registered with `__cxa_thread_atexit_impl`… C++ plugins can be compiled
   with `-fno-use-cxa-atexit` to disable the use of `__cxa_thread_atexit`. But I can't find a way to do this with Rust
   plugins." Their workaround, verbatim: "**the only work around is to not unload old plugin and make sure to use a
   different name for each plugin version.**" Any `thread_local!` with a `Drop` type in the plugin pins it.
2. **Unload may not happen at all, and errors are swallowed.** `libloading::Library::close`: "This method might be a
   no-op, depending on the flags with which the `Library` was opened, what library was opened or other platform
   specifics… the implementation of `Drop` for `Library` will close the library and ignore the errors were they arise."
3. **Termination routines run at unload and you cannot audit them.** `Library::new` safety docs: "the callers of this
   function must also ensure that execution of the termination routines contained within the library is safe as well.
   These routines may be executed when the library is unloaded." Rust statics with destructors, `atexit` handlers, and
   allocator state all execute at a moment you don't control.
4. **Dangling references survive unload.** Trait objects, `TypeId`-keyed maps, function pointers stored in your registry,
   `Arc<dyn PhoenixPlugin>` clones held by a task, and `std` internals (panic runtime, backtrace symbolization) can all
   outlive the mapping. Use-after-unload is UB, not an error you can catch.

Net: you can *load* a second copy, but you cannot reliably *unload* the first. Repeated upgrades leak address space and
TLS blocks until restart. Marking this "unsafe but works in practice" is how plugin hosts acquire mysterious
shutdown crashes.

### Established alternatives

| Approach | How it works | Cost | Precedent |
|---|---|---|---|
| **Process respawn** | kill child, start new one, re-handshake | full state loss unless externalized; tens of ms | go-plugin (`ReattachConfig` even allows *host* upgrade while plugin runs); VS Code reloads its extension host |
| **Wasm instance replacement** | drop the `Store` (deallocates all guest memory), instantiate the new `Component`; old instance dies with its store | re-instantiation + re-`activate()`; no unload problem because there is no native code | Zed extensions; Wasmtime's own model — "Dropping a `Store` will deallocate all memory associated with WebAssembly objects" |
| **Double-buffered registry swap** | two registries; build new snapshot, health-check it, atomically publish; old snapshot drains | needs `ArcSwap`/`RwLock` + in-flight tracking; brief double memory | standard for in-process service registries |

For Phoenix specifically, the third mechanism is already half-built: `PluginComposition` / `plan_activation` compute an
ordered mount plan, and activation failure already rolls back registrations
(`docs/PLUGIN_SYSTEM_RESEARCH.md`, "Activation failure rolls back registrations and unmounts previously activated
plugins in reverse order"). Hot reload is then: build a *new* composition beside the live one, run `activate` +
`health_check` on it, swap the `Arc`, drop the old — never touch a dylib.

**Rule to adopt:** *the unit of upgrade is the unit of isolation.* Wasm instance for untrusted plugins, process for
native ones. Nothing in this survey supports in-place native unloading.

---

## Recommendation

**Choose: a WIT-defined Component Model ABI executed by Wasmtime 48.x with WASI 0.2 worlds, one `Store` per plugin, as
the boundary for untrusted third-party plugins — and keep the existing JSON-RPC/stdio process host for native plugins
that need real system access. Do not use Extism as the primary boundary. Do not add native dylib loading.**

Concretely:

1. **ABI.** Author a WIT package `phoenix:plugin@1.0.0` mirroring the trait you already have:
   `manifest()`, `validate-settings(json)`, `activate()`, `health-check()`, `deactivate()`, plus an exported
   `tools` interface with `list() -> list<tool-spec>` and `call(name, arguments-json) -> tool-output`. Keep JSON at the
   boundary for arguments/results *initially* (your `ToolOutput` already is `serde_json::Value`), but express lifecycle
   and tool descriptors as real WIT records so the types are checked by `bindgen!` rather than by string comparison.
2. **ABI versioning.** Map `PLUGIN_API_VERSION: u32 = 1` (`manifest.rs:8`) onto the WIT package version. WIT's
   semver-in-package-name gives you the same fail-closed check you already implement at
   `crates/kernel/phoenix-plugins/src/manifest.rs:204` (`if manifest.api_version != SUPPORTED_API_VERSION`) but enforced by
   linker resolution instead of a runtime comparison.
3. **WASI target: 0.2 now, 0.3 additive.** Build plugins to `wasm32-wasip2`. Rationale, from `wasi.dev`: 0.2 is "Stable,
   superseded by 0.3" but "most other toolchains still target WASI 0.2", while "Wasmtime 46 and later runs 0.3
   components by default" — so 0.2 artifacts run unchanged on 48.x and you keep Python/JS PDK authors in scope. Move the
   default to 0.3 when you need `stream<T>`/`future<T>` for streaming tool output.
4. **Permissions → imports, mechanically.** Your six labels (`manifest.rs:34-41`) get a 1:1 mapping to linker
   configuration, and the mapping is the *only* source of authority:
   - `filesystem.read` → `preopened_dir(host, guest, DirPerms::READ, FilePerms::READ)`
   - `filesystem.write` → `preopened_dir(host, guest, DirPerms::all(), FilePerms::all())` on a dedicated per-plugin dir
   - `network.egress` → `socket_addr_check` against the plugin's declared allowlist, **never** `inherit_network()`
   - `services.read` / `services.provide` / `tools.register` → host functions you register, gated on the manifest
   Compute the granted set from WIT imports and diff it against the manifest before instantiation; a component importing
   `wasi:http` without `network.egress` fails closed.
5. **Resource policy per plugin.** `StoreLimitsBuilder::new().memory_size(N).table_elements(M)` (both unlimited by
   default — set them); epoch interruption with a supervision thread calling `increment_epoch` on a fixed tick (cheaper
   than fuel, 2-3x per Wasmtime's own docs) *plus* a hard `memory_size` so the `memory.copy` preemption gap is bounded;
   `tokio::time::timeout` around every call; an explicit byte cap on everything copied out of the guest. Use fuel instead
   of epoch only where you need deterministic per-call cost accounting.
6. **Isolation boundary = process *and* wasm, layered.** Wasm contains the plugin's memory and authority; a separate
   process (or thread + `catch_unwind`, at minimum) contains host-side panics and host-side allocation. Given
   CVE-2026-115391 showed the *host* buffering guest-sized data, run the wasm engine in the plugin-host process rather
   than the agent core if you can afford it.
7. **Signing.** Ed25519 detached (minisign format, trusted comment carrying `id`/`version`/`sha256`) against a pinned key
   in the binary. Offline verify, offline sign, downgrade-resistant. Add cosign bundles later for CI-published plugins.
8. **Hot reload.** New `Store` + new instance → `activate` → `health_check` → atomic `ArcSwap` of the registry snapshot →
   drain and drop the old `Store`. Native/process plugins: kill + respawn. Never `dlclose`.

**Why not Extism.** It would save the WIT/bindgen work and give 15 host SDKs immediately, but it makes your plugin ABI a
third party's (kernel module + PDK + XTP schema, not WIT, no resource handles, no static import analysis), and it pins
its own Wasmtime — v1.30.0 (2026-06-04) bundles **wasmtime 43**, inside the affected range of the 2026-08-20 advisories,
with no Extism release published since. For a boundary whose purpose is containing hostile code, owning the ABI and the
runtime version is the whole game.

**Why not process-only.** It already exists in-tree (`host.rs`), it is the right tool for native plugins, and it gives
better crash isolation than wasm — but it gives **no capability confinement**: a child process has the user's full
filesystem and network authority. "Untrusted third-party plugins" over a bare child process is isolation theatre unless
you also ship per-OS sandboxing.

**Confidence.** High that the Component Model + WASI is the correct ABI family and that Wasmtime is the right engine
(primary sources, shipping precedents in Zed and Wasmtime's own docs). High that native unload is not viable. Medium on
the exact WASI 0.2-vs-0.3 split for your authors — that is a toolchain-ecosystem bet that should be re-checked when the
Python/JS PDKs move. Unverified: whether Extism backported the cap-std fix; whether Cap'n Proto is used as a plugin
protocol by any shipping agent platform.

---

## Sources

**Phoenix (primary, this workspace)**
- `crates/kernel/phoenix-plugin-sdk/src/plugin.rs:38-70` — `PhoenixPlugin`, `PluginFactory`, `PhoenixTool`
- `crates/kernel/phoenix-plugin-sdk/src/lib.rs:1-8` — "not a stable native-library ABI"
- `crates/kernel/phoenix-plugins/src/manifest.rs:28-41,85-90,204` — `SUPPORTED_API_VERSION`, `KNOWN_PERMISSIONS`, enforcement gap
- `crates/kernel/phoenix-plugins/src/host.rs:14-19,121,173-188,335,503` — existing JSON-RPC/stdio process host
- `docs/PLUGIN_SYSTEM_RESEARCH.md:29,57` — dylib prohibition; phase-4 "Extism vs Wasmtime" question
- commit `5f6baa6` (2026-10-20) — external plugin host landed after the research doc

**Wasmtime**
- https://github.com/bytecodealliance/wasmtime/releases — 48.0.2 (2026-09-10), 48.0.0/48.0.1, 49.0.0-rc.1, 47.0.4/46.0.3 security releases
- https://docs.wasmtime.dev/security.html — sandbox guarantees, Spectre status, terminal-escape filtering
- https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html — `consume_fuel`, `epoch_interruption`, `max_wasm_stack`, `memory.copy` limitation, fuel-vs-epoch 2-3x
- https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html — `memory_size`, `table_elements`, `instances`, defaults
- https://docs.rs/wasmtime/latest/wasmtime/ — `Store` deallocation semantics, `component::Resource`
- https://crates.io/api/v1/crates/wasmtime — crate metadata (stale index at access)

**Security advisories**
- https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-vqjp-4c8c-hfgg — CVE-2026-115392, CVSS 8.8, filesystem sandbox escape, cap-std trailing slash, fixed 48.0.0
- https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-x84v-gj2h-g759 — CVE-2026-115391, CVSS 6.9, unbounded host buffering of guest-sized data

**Component Model / WASI**
- https://wasi.dev/ — capability-based sandbox, no ambient authority
- https://wasi.dev/releases — release table (0.3 stable/current, 0.2 superseded), "Wasmtime 46 and later", Phase 3 status, 0.3.1 feature adoption 2026-08-06
- https://component-model.bytecodealliance.org/design/why-component-model.html — core-module limits, WIT, Canonical ABI, no memory export, graph analysis
- https://docs.rs/wasmtime-wasi/latest/wasmtime_wasi/struct.WasiCtxBuilder.html — preopens, `DirPerms`/`FilePerms`, `socket_addr_check`, network defaults

**Extism**
- https://github.com/extism/extism — repo metadata (not archived, pushed 2026-07-16, 5,701 stars)
- https://github.com/extism/extism/releases — v1.30.0 (2026-06-04, wasmtime v43), v1.21.0, v1.20.0, v1.13.0
- https://raw.githubusercontent.com/extism/extism/main/README.md — 15 host SDKs, 10 PDKs, "HTTP without WASI", kernel/PDK architecture, XTP Bindgen
- https://extism.org/docs/overview
- https://crates.io/api/v1/crates/extism — crate metadata (index behind GitHub)

**Out-of-process precedents**
- https://microsoft.github.io/language-server-protocol/overviews/lsp/overview/ — separate process, JSON-RPC
- https://modelcontextprotocol.io/specification/2025-06-18/basic/transports — stdio + Streamable HTTP, Origin/DNS-rebinding warning
- https://raw.githubusercontent.com/hashicorp/go-plugin/main/README.md — net/rpc/gRPC, yamux, TLS, reattach, "can't crash your host process", perf stance
- https://code.visualstudio.com/api/advanced-topics/extension-host — separate Node host, stability rationale
- https://zed.dev/docs/extensions/developing-extensions — `wasm32-wasip2`, `zed_extension_api = "0.1.0"`, `register_extension!`

**Supply chain**
- https://docs.sigstore.dev/cosign/verifying/verify/ — keyless `verify-blob --bundle`, identity/issuer flags, offline bundle format
- https://jedisct1.github.io/minisign/ — Ed25519, Blake2b-512 prehash, trusted comments for downgrade protection, `-P` pinned key

**Native unload**
- https://github.com/rust-lang/rust/issues/59629 — TLS destructors prevent `dlclose`; open since 2019
- https://docs.rs/libloading/latest/libloading/struct.Library.html — `close` "might be a no-op", termination routines run on unload
