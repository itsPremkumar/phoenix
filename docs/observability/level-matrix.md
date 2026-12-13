# Phoenix level matrix

**Status:** level policy and the runtime controls available today (Task 0.1 of
the observability hardening plan).
**Companion:** [`event-schema.md`](event-schema.md) defines event names, fields
and forbidden values.

## Level policy (verbatim from the plan)

| Level | Use | Examples |
|---|---|---|
| `ERROR` | Actionable failure; a human must act | startup aborted, migration drift, DB unreachable after retries, run failed permanently |
| `WARN` | Degraded but continuing, or a self-repair that will repeat | embedder fallback, legacy pointer repaired, retry succeeded after failure |
| `INFO` | Lifecycle milestones, once per transition | server listening, migration applied, plugin activated, run started/finished |
| `DEBUG` | Per-call detail for a developer | request completed, model call params (redacted), supervisor decision inputs |
| `TRACE` | Payload-level detail, never on by default | tool result bodies, SSE chunks |

Never log at `INFO` inside a hot loop. A site that can fire more than once per
second must be `debug`, rate-limited, or counted in metrics instead.

## How to choose a level

| Question | Level |
|---|---|
| Does a human have to act for Phoenix to recover? | `ERROR` |
| Is Phoenix degraded, retrying, or self-repairing, and will it continue? | `WARN` |
| Is this a lifecycle transition that happens once (start, ready, applied, activated, finished)? | `INFO` |
| Is this per-call detail a developer needs while reproducing? | `DEBUG` |
| Is this a payload body (tool result, SSE chunk, full request)? | `TRACE` |

Rules that follow from the policy:

- A repeating warning is a `WARN` only if it is deduped or rate-limited;
  otherwise it is `DEBUG` plus a metric. The current codebase has 402 `WARN`
  sites against 99 `DEBUG` sites (917 total, recomputed 2026-12-13), so the default for a new non-actionable site
  is **not** `WARN`.
- `ERROR` means "a human must act", not "this request failed". A 404 or a
  validation error is `DEBUG`; a 5xx with no automatic recovery is `ERROR`.
- Never log at `INFO` in a per-request, per-token or per-chunk path.
- The same event may have different levels per outcome (see
  `phoenix.api.request.completed`); the level is chosen from the outcome, not
  from the call site.

## Class x level matrix

| Event class | Production baseline | Debug build | Ceiling in a hot path | Notes |
|---|---|---|---|---|
| startup | INFO | DEBUG | INFO | one sequence per boot |
| migration | INFO, ERROR on failure | DEBUG | INFO | rare, audit-critical |
| db | INFO for open/recovery; WARN for slow/retry | DEBUG | WARN (rate-limited) | never log parameters |
| api | ERROR 5xx; DEBUG 4xx; TRACE 2xx | DEBUG | DEBUG | probes excluded above DEBUG |
| run | INFO | INFO | INFO | one pair per run |
| model | INFO end; DEBUG start | DEBUG | INFO | never prompt or response text |
| tool | INFO call; DEBUG arguments; TRACE result | DEBUG | INFO | arguments redacted and bounded |
| plugin | INFO | INFO | INFO | one sequence per activation |
| supervisor | INFO decisions; DEBUG waiting | DEBUG | INFO | waiting at most once per 30 s |
| ui | ERROR/WARN failures | DEBUG | WARN | browser ring buffer, 200 entries |

## Runtime controls

### The log filter: `RUST_LOG`

The CLI subscriber is created in `crates/hosts/phoenix-cli/src/main.rs`
(`init_tracing`, line 914):

```rust
let filter = tracing_subscriber::EnvFilter::try_from_default_env()
    .unwrap_or_else(|_| "phoenix=info,tower_http=info".into());
```

`EnvFilter::try_from_default_env()` reads **`RUST_LOG`**. The fallback when it is
unset or invalid is `phoenix=info,tower_http=info`.

Examples:

```powershell
$env:RUST_LOG = "phoenix=debug"                       # all Phoenix crates at debug
$env:RUST_LOG = "phoenix=info,tower_http=debug"       # the default plus HTTP detail
$env:RUST_LOG = "phoenix_api=trace,phoenix_models=debug"
```

### PHOENIX_* environment variables

`rg -n "EnvFilter|RUST_LOG|PHOENIX_LOG" crates --glob '*.rs'` returns only:

```
crates\hosts\phoenix-cli\src\main.rs:915:    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
crates\platform\observability\phoenix-observability\src\lib.rs:25:    use tracing_subscriber::EnvFilter;
crates\platform\observability\phoenix-observability\src\lib.rs:26:    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
```

- **There is no `PHOENIX_LOG` variable today.** A repo-wide search finds only
  `PHOENIX_LOGIN_HEADING` (an onboarding string), which is unrelated.
- `PHOENIX_HOME` relocates the state home and therefore the log directory
  (`%APPDATA%\phoenix` by default, `C:\ProgramData\phoenix` for a system-scope
  Windows service; the generated task launcher pins `PHOENIX_HOME` for SYSTEM).
- `PHOENIX_CONFIG` selects the config file, which can change
  `[service] log_dir`, `log_max_bytes` and `log_max_files`.
- No other `PHOENIX_*` variable affects the tracing filter or log format.

### JSON logs

The intended switch is `[observability] log_format` in the Phoenix config
(`"text"` is the default, `"json"` is the documented alternative). The
implementation exists in `phoenix_observability::init_tracing(level, format)`:
`"json"` builds a JSON subscriber, anything else a compact text subscriber.

**Caveat, verified in this tree:** the CLI never calls that helper and never
reads `[observability] log_format`; `init_tracing` in `main.rs` always builds
the text `fmt` layer. So JSON logs are **not enableable from `phoenix serve`
today** - wiring `log_format` into the CLI subscriber is a code change for a
later task. `--json` flags on CLI commands control command output, not logs;
diagnostic output goes to stderr for non-service commands so it cannot corrupt
`--json` stdout.

### tokio-console (async debugging)

The `tokio-console` feature is declared in `crates/hosts/phoenix-cli/Cargo.toml`
as `tokio-console = ["dep:console-subscriber", "tokio/tracing"]`. When enabled,
`init_tracing` adds `tokio=trace` and `runtime=trace`, installs
`console_subscriber::ConsoleLayer` (honouring console-subscriber's own
environment via `with_default_env()`), and keeps the normal fmt layer.

On this host (build memory is constrained), run:

```powershell
$env:CARGO_TARGET_DIR = 'C:\phx-t'
cargo run -p phoenix-cli --locked -j 1 --features tokio-console -- serve
```

then, in a second terminal:

```powershell
tokio-console
```

The console shows Tokio tasks, their poll times and their spans; the ordinary
text log keeps flowing to stderr (or to `supervisor.log` for the `service`
subcommand).

## Log locations

### Service logs

| Scope | Directory |
|---|---|
| Per-user (default) | `%APPDATA%\phoenix\logs` |
| System service (Windows) | `C:\ProgramData\phoenix\logs` |
| Override | `[service] log_dir` in the Phoenix config (default empty) |
| Relocation | `PHOENIX_HOME` |

Files in the log directory:

| File | Writer | Contents |
|---|---|---|
| `server.log` | supervisor redirects the child server's stdout and stderr here | the server's own tracing output and panics |
| `supervisor.log` | the `phoenix service run` process (`TeeWriter`: stdout + file) | supervisor decisions, restarts, recovery |
| `supervisor.err.log` | service manager stderr redirect (for example the launchd `StandardErrorPath`) | early startup errors that happen before tracing is initialised |
| `*.log.1` ... `*.log.N` | rotation | previous generations |

`phoenix service logs [--lines N]` prints the tail of every file in the log
directory (default 50 lines) and is the intended way to read them.

### Rotation

Rotation is size-gated and controlled by `[service]`:

| Setting | Default |
|---|---|
| `log_max_bytes` | `67108864` (64 MiB) |
| `log_max_files` | `10` |
| `log_dir` | `""` (use `<state home>\logs`) |

The supervisor opens `server.log` through `RotatingLog` at every child start
and the supervisor's own writer rotates in place before a write would cross
the cap. Rotated files are renamed to `<name>.1`, `<name>.2`, ... and the oldest
is deleted. A system-scope install shares one log directory between the
supervisor and the server it manages.

### Tray and frontend logs

| File | Contents |
|---|---|
| `%APPDATA%\phoenix\tray\stdout.log` | PowerShell tray host stdout (path not located in-tree — unverified) |
| `%APPDATA%\phoenix\tray\stderr.log` | PowerShell tray host stderr (path not located in-tree — unverified) |
| `%APPDATA%\phoenix\logs\frontend.stdout.log` | Vite dev server stdout when `phoenix tray --open` starts it (`tray.rs:526`) |
| `%APPDATA%\phoenix\logs\frontend.stderr.log` | Vite dev server stderr (`tray.rs:527`) |

The tray runs in the operator's session, so it always uses the per-user home
(`%APPDATA%\phoenix\tray`), even when the service itself runs under
`C:\ProgramData\phoenix`.

## Current level distribution

From a textual `git grep` inventory over `crates/**/*.rs` (includes test code
and comments; 917 `tracing` macro sites, recomputed 2026-12-13):

| Level | Sites | Share |
|---|---:|---:|
| `WARN` | 402 | 44% |
| `INFO` | 279 | 30% |
| `ERROR` | 120 | 13% |
| `DEBUG` | 99 | 11% |
| `TRACE` | 18 | 2% |

The warning-heavy baseline is the risk the plan's Review Focus names
("warning storms hiding the real error"). New sites should move the
distribution toward `DEBUG`/`TRACE` for per-call detail, not toward `WARN`.

## Known gaps (recorded, not fixed by this task)

- No `PHOENIX_LOG` variable exists; filtering is `RUST_LOG` only.
- JSON logs are implemented in `phoenix-observability` but not wired into the
  CLI, and `[observability] log_format` is currently unused by the subscriber.
- The plan's Task 4.1 says 5xx request completion is `INFO`, but its own test
  expects a 500 at `ERROR`; this matrix follows the test and the level policy.
- `supervisor.log` is written under `state_home()\logs` even when
  `[service] log_dir` points elsewhere; `server.log` follows `log_dir`. With a
  custom `log_dir`, `phoenix service logs` therefore does not show
  `supervisor.log`. (Nuance: supervisor-crate paths honor `log_dir` via
  `ServicePaths::with_log_dir` (`phoenix-supervisor/src/state.rs:44-48`); the
  gap is the CLI writer path at `main.rs:980`.)
- The inventory counts test modules and vendored `swiftide` code; it is a
  baseline of macro sites, not of production-only logging.
