# Code Mode

Code Mode changes how a model reaches tools. Instead of asking for one operation, waiting
for its result and then deciding what to do next, the model writes a **program**. The
program composes the calls, filters the results and shapes the answer, and only what the
program returns reaches the model's context.

This is the idea behind [Anthropic's Programmatic Tool Calling][ptc], [Cloudflare's Code
Mode][cf], [OpenCode 2.0's `execute` tool][oc] and the `pi` coding agent's Code Mode
extension. Phoenix implements it as a first-class tool.

[ptc]: https://www.anthropic.com/engineering/advanced-tool-use
[cf]: https://developers.cloudflare.com/agents/tools/codemode/
[oc]: https://opencode.ai/v2/docs/tools/

## Why

Ordinary tool calling has two costs that grow with the size of the job:

1. **Round trips.** Every tool call is a full inference pass. A five-step job is five
   passes, and the model has to read, compare and synthesise every intermediate result in
   prose before it can act on it.
2. **Context.** Every intermediate result lands in the context window, whether or not the
   model needs it. Anthropic measured a 200 KB expense report turning into a 1 KB result
   when the same work ran as code.

A program moves the intermediate logic out of the model. The model writes the plan once;
the program does the loop, the filter, the parallel batch and the aggregation. The
inference happens once.

Phoenix keeps the ordinary path. Code Mode is opt-in, and `bridge` mode lets a model use
either shape.

## The shape of it

The model gets one tool, `code_mode`, with three operations:

| Operation | What it does |
| --- | --- |
| `list_functions` | The names of the tools a program may call, with a one-line summary each. |
| `get_function_details` | One tool's description and JSON argument schema. |
| `execute_javascript` | Runs a program. |

A program is JavaScript that defines one async function:

```javascript
async function run() {
  const [readme, manifest] = await Promise.all([
    tools.call("fs_read", { path: "README.md" }),
    tools.call("fs_read", { path: "package.json" })
  ]);
  const versions = Object.keys(manifest.dependencies || {});
  console.log(`read ${versions.length} dependencies`);
  return { name: manifest.name, versions };
}
```

`tools.call(name, arguments)` returns a promise for the tool's JSON result. `console.log`
is captured and returned beside the result. The program defines `run()` and the runtime
calls it; the value it returns is the tool's output.

## What a program can reach

A program runs in a sandbox with **no filesystem, no shell, no network, no packages, no
environment and no timers**. `tools.call` is the only way out, and every call is
dispatched by the host through `ToolRegistry::invoke` — the same path a direct tool call
takes. The inner tool's own risk class, policy decision, approval state, timeout, output
bound and cancellation all apply. A program cannot reach a tool the operator has not
enabled, and it cannot reach a tool the policy denies.

The sandbox is a fresh [Boa][boa] context per program, with a context-wide instruction
budget, a loop-iteration limit and a recursion limit, so a runaway program stops rather
than taking the run with it. Each program runs on its own worker thread, so a program that
never yields cannot block Phoenix's runtime, and the number of concurrent programs is
bounded.

[boa]: https://github.com/boa-dev/boa

## The permission model

This is the part that matters. Code Mode must not become a way around Phoenix's approval
flow.

**Every inner call is decided on its own.** A program that calls a destructive tool
without the operator's approval gets an error inside the program, exactly as a direct
call would be held. The program does not get to launder a risky call through a wrapper.

**The program itself is decided by the tools it names.** Before the program runs,
Phoenix reads the tool names the program writes as literals and applies the strictest
decision among them:

* A program that only reads is a read, and runs.
* A program that names a destructive tool is held for an approval, and the operator sees
  the program text — which is where the tool name is.

**An approval covers the tools the program names in plain sight.** When the operator
approves a program, the tools it names may run. A tool name the program *computes* earns
nothing: the program is held for approval instead, and each of its calls is then judged on
its own with nothing carried over.

**A denial is always terminal.** The deny list, read-only mode, a missing capability and
a `forbidden` execpolicy rule all apply inside a program exactly as they apply outside
one. An approval never widens a denial.

**The gate applies.** With `[security] gate.enabled` on, `code_mode` is a capability like
any other and must be classified in the gate matrix. An unclassified capability is
refused at every origin — the same fail-closed rule every other capability follows.

## Configuration

```toml
[code_mode]
mode = "off"        # off | bridge | full
timeout_ms = 120000
max_output_bytes = 1048576
max_code_bytes = 131072
worker_slots = 4
```

### The three modes

| Mode | What the model sees | When to use it |
| --- | --- | --- |
| `off` | The ordinary catalogue. | The default. |
| `bridge` | The ordinary catalogue *and* the program tool. | Trying Code Mode without giving anything up. |
| `full` | The program tool, plus the plan and the skill loader. | The context saving is real here: the catalogue is no longer sent with every request. |

In `full` mode the catalogue is not sent with the request at all. The model discovers the
tools through `list_functions` and `get_function_details`, so only the definitions it
actually asks for enter the context.

`[tools] default_timeout_ms` is still an upper bound on a program.

## Where it lives

| Piece | File |
| --- | --- |
| The sandboxed runtime | [`crates/plugins/tools/phoenix-code-mode/src/javascript.rs`](../crates/plugins/tools/phoenix-code-mode/src/javascript.rs) |
| The tool catalogue | [`crates/plugins/tools/phoenix-code-mode/src/catalog.rs`](../crates/plugins/tools/phoenix-code-mode/src/catalog.rs) |
| The static read of a program | [`crates/plugins/tools/phoenix-code-mode/src/scan.rs`](../crates/plugins/tools/phoenix-code-mode/src/scan.rs) |
| The tool itself | [`crates/plugins/tools/phoenix-tools/src/code_mode.rs`](../crates/plugins/tools/phoenix-tools/src/code_mode.rs) |
| The configuration | [`crates/kernel/phoenix-config/src/lib.rs`](../crates/kernel/phoenix-config/src/lib.rs) (`CodeModeSettings`) |

The engine crate depends on nothing but `phoenix-core`, so the JavaScript runtime cannot
reach the tool registry, the store or the network. The registry wires it up and keeps the
authorization.

## The static read is not the authorization

The scan in `scan.rs` reads a program as text to find the tool names it writes. It is a
convenience, not a security boundary, and it is written to fail closed:

* A name the scan cannot read earns no approval.
* A name the scan reads but the runtime does not see — a computed property, an `eval` —
  still earns no approval, because the check is on the *name*, and a computed name is not
  in the set.
* The runtime check happens on every call, whatever the scan said.

So the worst a program can do is fail to run a tool it was never approved for.

## Related

* [`docs/research/code-mode-research.md`](research/code-mode-research.md) — the survey of
  how the other harnesses do it, and what was taken from each.
* [`docs/CODEX_PARITY_PROGRAM.md`](CODEX_PARITY_PROGRAM.md) — the Codex parity ledger.
* The [tool search bridge](HERMES_AGENT_FEATURE_MATRIX.md) solves the same context problem a
  different way: it hides the catalogue behind three discovery tools instead of replacing
  the calls. The two compose — `tool_search` still works inside a program.
