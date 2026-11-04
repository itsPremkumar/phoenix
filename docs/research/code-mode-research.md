# Code Mode: the survey and the decisions

This is the research that preceded [`CODE_MODE.md`](../CODE_MODE.md). It records what the
other harnesses do, what Phoenix took from each of them, and what Phoenix deliberately did
not take.

*Surveyed 22 October 2026.*

## The idea

Code Mode is a tool-use *shape*, not a feature. In the ordinary shape the model requests
one operation, receives its result and then decides what to do next; every step is a full
inference pass and every intermediate result enters the context. In Code Mode the model
writes a program that composes the calls, and only the program's return value enters the
context.

The lineage is worth stating because it explains the shape:

| Source | Date | Contribution |
| --- | --- | --- |
| [Cloudflare's Code Mode][cf] | 2024→ | The name and the framing: "code as a plan". The model receives *one* code-execution tool. |
| [Anthropic's Tool Search Tool][ts] | Nov 2025 | Progressive discovery: don't send the catalogue, let the model search for the tool it needs. |
| [Anthropic's Programmatic Tool Calling][ptc] | Nov 2025 | The measured numbers: 37% fewer tokens, one inference pass instead of twenty. |
| [Anthropic's code execution with MCP][mcp] | Nov 2025 | Tool definitions and results never have to enter the context at all. |
| [Anthropic's Tool Use Examples][ex] | Nov 2025 | Schemas cannot express usage; examples can. |
| [OpenCode 2.0][oc] | Oct 2026 | The shipping product shape: an `execute` tool that runs JavaScript, with MCP tools reached through it by default and `codemode: false` to opt out. |
| [pi coding agent][pi] | 2026 | Code Mode as an *extension*: a programmable extension rather than a built-in, and a four-tool core the rest is built on. |
| [Goose `code_execution`][goose] | 2026 | The reference implementation Phoenix's runtime is adapted from. |

[cf]: https://developers.cloudflare.com/agents/tools/codemode/
[ts]: https://www.anthropic.com/engineering/advanced-tool-use#tool-search-tool
[ptc]: https://www.anthropic.com/engineering/advanced-tool-use#programmatic-tool-calling
[mcp]: https://www.anthropic.com/engineering/code-execution-with-mcp
[ex]: https://www.anthropic.com/engineering/advanced-tool-use#tool-use-examples
[oc]: https://opencode.ai/v2/docs/tools/
[pi]: https://github.com/parallel-web/pi
[goose]: https://github.com/block/goose

## What the sources agree on

**One tool, not many.** Cloudflare, Anthropic and OpenCode all replace the tool list with
a single code-execution tool. The catalogue is discovered on demand, not shipped.

**Intermediate results stay out of the context.** This is the whole point. Anthropic
measured PTC cutting a 200 KB expense report down to a 1 KB result; Goose's implementation
returns only what the script returns, and only that reaches the model.

**The sandbox has no ambient authority.** Goose's instructions are explicit: *"JavaScript
contexts are isolated, with no filesystem, shell, network, packages, or environment access;
use discovered tools for authorized external operations."* Anthropic's code execution runs
in a sandboxed environment. OpenCode's runtime has *"no direct filesystem access, imports,
or timers"* — only `fetch` for HTTP.

**Nested tools keep their own permissions.** OpenCode's documentation is explicit: *"Nested
built-in and MCP tools still enforce their own permissions."* Anthropic's PTC has the same
property: a tool called from code goes through the same `tool_use` request/response cycle.

**Control flow belongs in the code.** Anthropic's argument is that loops, conditionals and
data transformations are explicit in code rather than implicit in the model's reasoning, and
that this is both more reliable and faster.

## The differences that mattered

### Python or JavaScript?

Anthropic's PTC uses Python; OpenCode and Cloudflare use JavaScript; Goose uses JavaScript.

JavaScript won in Phoenix, for two reasons. First, the model already writes JavaScript in
every other context, and a language switch is a tax on every program. Second, Boa — a pure
Rust JavaScript engine — is the only engine in the Rust ecosystem that needs no C toolchain
and no prebuilt binary, which matters for a project that ships on Windows, Linux and macOS
from one Cargo workspace.

`deno_core` was considered and rejected: it is a full runtime with its own op-loader and
permission model, its API churns between versions, and it is far larger than the job.
`rquickjs` needs a C compiler on every platform. `rusty_v8` needs a prebuilt binary or a
V8 source build.

### One tool or three?

Goose exposes three: `list_functions`, `get_function_details` and `execute_javascript`.
OpenCode exposes one: `execute`, with the catalogue handed to the runtime.

Phoenix exposes **one tool with three operations**. The reason is Phoenix's tool-calling
shape: a tool call is one name and one arguments object, so three tools would mean three
definitions in the provider's tool list and three chances for the model to pick the wrong
one. One tool with an `operation` field is one definition, and the operations are
mutually exclusive by construction.

### The tool catalogue

Anthropic's Tool Search Tool defers tool *definitions* until the model searches for them.
Goose keeps the catalogue out of the context entirely and lets the script discover it at
run time with `list_functions`.

Phoenix takes Goose's approach, because Phoenix already has a discovery mechanism —
`tool_search`, `tool_describe` and `tool_call` — and because the catalogue a program sees
is *data* the host controls, not text the model has to be trusted with.

### The trust gate

Nothing in the sources addresses this, and it is the question that decides whether Code
Mode is safe to ship in a system that has a permission model.

Anthropic's PTC has `allowed_callers`: a tool opts in to being callable from code, and
the API then converts the tool definition into a Python function. The opt-in is per-tool
and lives with the API caller, not with the model.

Phoenix's equivalent is stronger and different: the *host* keeps the authorization, and a
program's call goes back through `ToolRegistry::invoke` — the same path a direct call
takes. The program is not given a way to call a tool; it is given a way to *ask* the host
to call one, and the host answers the request the same way it answers a model request.

## The decisions

### The runtime is its own crate

`crates/plugins/tools/phoenix-code-mode` depends on `phoenix-core` and nothing else. It cannot reach the
tool registry, the store, the network or the filesystem. The registry wires it up.

### A program is decided by the tools it names

Before the program runs, Phoenix reads the tool names it writes as literals and applies
the strictest decision among them. A program that only reads is a read. A program that
names a destructive tool is held for an approval, with the program text in front of the
operator.

This is the piece the sources do not have, and it is the piece that makes the mode safe
here: it turns "the model wrote a program" from an opaque event into a reviewable one.

### An approval covers named tools only

A name the program computes earns no approval. The program is held instead, and each of
its calls is judged on its own.

The alternative — carrying the approval into every inner call — would let one approval
cover a tool the operator never saw. The rule is therefore narrow on purpose: the
operator approved *this program text*, and the tools in that text are what the approval
covers.

### The static read is not the boundary

The scan is a plain text scan, not a parser, and it is written to fail closed. A name it
cannot read earns no approval, and the runtime check happens on every call regardless.

The scan does not need to be a parser because the runtime is the boundary. A program that
hides a tool name behind `eval` or a computed property does not gain the ability to call
it: the inner call is judged by the same policy, and it has no approval to carry.

### Three modes, off by default

`off`, `bridge` and `full`. Phoenix ships the ordinary tool-calling path and does not
remove it. `bridge` is the safe way to try the mode: the model may use either shape, and
nothing is taken away.

## What was not taken

| Not taken | Why |
| --- | --- |
| `fetch` inside the program | OpenCode's runtime offers it. Phoenix does not: a program that reaches the network directly bypasses the egress guard that every Phoenix tool goes through. Network access is a tool, and tools are governed. |
| A `codemode: false` opt-out per MCP server | OpenCode has it. Phoenix's equivalent is the toolset selection, which already narrows the catalogue per operator and per task. |
| Module imports | Goose's `IdleModuleLoader` refuses them, and so does Phoenix's. |
| Python | See above. |
| Anthropic's `defer_loading` and `input_examples` | These are API-level features of the Anthropic API. Phoenix has its own equivalent need: the tool catalogue is already discovered on demand, and the tool descriptions are already written with usage examples. |
| A second tool-search mechanism | Phoenix already has `tool_search`. Code Mode uses it rather than replacing it. |

## The sources that were read

* `https://opencode.ai/v2/docs/tools/` — the `execute` tool, the sandbox rules, the
  permission model and the `codemode: false` server option.
* `https://www.anthropic.com/engineering/advanced-tool-use` — the Tool Search Tool,
  Programmatic Tool Calling and Tool Use Examples, with the measured numbers.
* `https://developers.cloudflare.com/agents/tools/codemode/` — the framing, the
  progressive-discovery surface (`codemode.search()`, `codemode.describe()`) and the
  guidance on when to use Code Mode instead of direct calls.
* `https://github.com/block/goose` — the `code_execution` platform extension and the Boa
  runtime, read as the reference implementation.
