# Claude Code modes: the backend feature set

Phoenix implements the backend of Claude Code's *modes* feature: the permission
postures a session runs under, and the machinery that makes a posture mean something.

This document is the contract. It says what was implemented, where each piece lives,
and — just as importantly — what the implementation deliberately does **not** do.

The research that shaped it is public documentation for Claude Code v2.1.x
(`code.claude.com/docs`), in particular:

- *Choose a permission mode* — the six modes, their names, and the rules about which
  of them may be set from a settings file.
- *Message your other Claude Code sessions* — cross-session messaging, `ListAgents`,
  `SendMessage`, `crossSessionInbound`, `isolatePeerMachines`, `dialogExpiry`.
- *Hooks reference* — the event catalogue and the decision-control shape.
- *Work with sessions* — the session lifecycle: continue, resume, fork.

---

## 1. The permission modes

### The six modes

| Mode | Wire name | What it does | Phoenix |
|---|---|---|---|
| Manual | `default` | Every gated call waits for a human. | `SessionMode::Default` |
| Edit automatically | `acceptEdits` | File edits are auto-approved; commands still ask. | `SessionMode::AcceptEdits` |
| Plan mode | `plan` | The session is read-only. | `SessionMode::Plan` |
| Auto mode | `auto` | A risk ceiling decides what runs unattended. | `SessionMode::Auto` |
| Allow only pre-approved tools | `dontAsk` | Only pre-approved calls run; nothing prompts. | `SessionMode::DontAsk` |
| Bypass permissions | `bypassPermissions` | Everything is approved; deny rules still apply. | `SessionMode::BypassPermissions` |

The wire names are Claude Code's, byte for byte. An operator who has written
`acceptEdits` in a settings file elsewhere can write it here.

### Where the code lives

| Piece | File |
|---|---|
| The modes, the resolution rules, the fold | `crates/compat/security/phoenix-trust/src/mode.rs` |
| The cross-session messaging policy | `crates/compat/security/phoenix-trust/src/messaging.rs` |
| The fold into a tool decision | `crates/plugins/tools/phoenix-tools/src/lib.rs` (`fold_mode`, `decision_in_mode`) |
| The mode on an invocation | `crates/plugins/tools/phoenix-tools/src/lifecycle.rs` (`ToolInvocation::mode`) |
| The mode on a session | `crates/phoenix-storage/src/threads.rs` (`thread_mode`, `set_thread_mode`) |
| The mode in a turn | `crates/plugins/agents/phoenix-agent/src/lib.rs` (`session_mode`, `resolve_mode_switch`) |
| The mode in the API | `crates/hosts/phoenix-api/src/routes/threads.rs` (`/mode`), `routes/sessions.rs` (`/modes`) |
| The mode on the command line | `crates/hosts/phoenix-cli/src/cli.rs` (`--permission-mode`) |
| The mode in the configuration | `crates/kernel/phoenix-config/src/lib.rs` (`PermissionsConfig`) |

### The two invariants

Everything about the modes follows from two rules, and they are the reason the feature
is worth having at all.

**1. A refusal is terminal.** A mode may turn "ask" into "allow". It may never turn
"deny" into "allow". An operator's deny rule is a denial in every mode, including
`bypassPermissions`. The fold is a single function — `phoenix_trust::fold_mode` — and
the denial check is the first thing it does.

**2. A widening mode cannot come from a settings file.** `auto` and
`bypassPermissions` widen what the operator's rules allow, so a settings file naming
them is *refused*, not silently ignored. The refusal is reported:

```json
{
  "configured_default": "bypassPermissions",
  "configured_default_honoured": false,
  "configured_default_reason": "`bypassPermissions` cannot be set from a settings file; it widens what the operator's rules allow, so it needs an explicit flag"
}
```

`default`, `acceptEdits`, `plan` and `dontAsk` are settable from a settings file.

### How a mode is resolved

The order is the one an operator expects:

1. `--permission-mode` on the command line.
2. `permissions.default_mode` in a settings file.
3. The built-in default (`default`).

`phoenix_trust::resolve_mode` implements it, and `ModeSource` records where the answer
came from, so the API can say *why* a session is in the mode it is in.

### How a mode changes a decision

The mode is the baseline; the operator's allow/ask/deny rules still decide everything
the mode does not cover. The fold is by capability *class*, not by tool name, so a new
tool inherits a sensible posture without being listed anywhere:

| Class | `default` | `acceptEdits` | `plan` | `auto` | `dontAsk` | `bypassPermissions` |
|---|---|---|---|---|---|---|
| Read | as the policy says | as the policy says | allowed | as the policy says | as the policy says | allowed |
| Edit | as the policy says | **allowed** | **refused** | allowed under the ceiling | **refused** | allowed |
| Execute | as the policy says | as the policy says | **refused** | allowed under the ceiling | **refused** | allowed |
| External | as the policy says | as the policy says | **refused** | allowed under the ceiling | **refused** | allowed |
| Plan | as the policy says | as the policy says | allowed | as the policy says | as the policy says | allowed |
| Message / Discover | as the policy says | as the policy says | as the policy says | as the policy says | **refused** | allowed |

Three rows need their terms spelled out, because the class alone does not tell the
whole story:

- **`plan` refuses on the risk, not on the class.** Anything that is not `ReadOnly` is
  refused, so `send_message` (which reaches another session, and is therefore
  `External`) is refused in plan mode, while `list_agents` (which only reads the
  registry) is not. The plan tool itself is exempt, because making a plan is the point
  of plan mode.
- **`dontAsk` refuses what it would otherwise have asked about**, whatever the class. A
  capability the policy already allows still runs.
- **`auto` uses its own risk ceiling** (`permissions.auto_max_risk`). That setting is
  deliberately *not* `security.max_auto_risk`: the latter is the base policy's ceiling
  and applies in every mode, while the `auto` mode's ceiling is the posture of one
  mode. An operator can widen it for the sessions that ask for it without widening
  every session. A ceiling that is not configured widens nothing.

`acceptEdits` approves the **edit** class only: `fs_write`, `fs_mkdir`, `fs_move`,
`fs_copy` and `apply_patch`. A command still asks, because a command is not an edit.

### Who may change a mode

| Who | What they may do |
|---|---|
| The operator (API, CLI) | Any mode. |
| The model (`switch_mode` tool) | Only a *narrower* mode, immediately. |
| The model, asking for a wider mode | A request, parked for the operator. |

The model's authority is bounded by `SessionMode::may_switch_to`. An agent that could
talk itself into `bypassPermissions` would be an agent that approves its own writes,
and the approval would mean nothing. So the model may always hand authority back
(`plan`, `dontAsk`), and a request to take authority is parked for the operator exactly
like any other call that needs a decision.

### The mode is a property of the session

The mode is stored on the thread (`threads.mode`), so it survives the process and
applies to the next turn. A resumed session keeps the mode it had; a flag overrides it.

---

## 2. Cross-session messaging

Two sessions that both run Phoenix can talk to each other. This is the feature Claude
Code shipped in v2.1.224 as *cross-session messaging*.

### The tools

| Tool | What it does |
|---|---|
| `list_agents` | Lists the sessions this runtime can reach, starting with the session's own name. |
| `send_message` | Delivers a short note to another session, addressed by name. |

A message is text the sender writes for the receiver. It is not the sender's
conversation history and not its files.

### The policy

| Setting | Where | What it does |
|---|---|---|
| `crossSessionInbound` | `messaging.cross_session_inbound` | `accept` delivers, `ask` holds, `refuse` drops. |
| `isolatePeerMachines` | `messaging.isolate_peer_machines` | A message that leaves the machine needs an explicit approval. |
| `dialogExpiry` | `messaging.dialog_expiry_minutes` | How long a held message waits for a human. Five minutes by default. |
| `machine_id` | `messaging.machine_id` | This host's identifier. The isolation boundary. |

`phoenix_trust::messaging` holds the policy and the decision function. The rules, in
the order they are applied:

1. `refuse` → the message is dropped. A refusal beats everything.
2. `isolatePeerMachines` and the two sessions are on different machines → the message
   is **held**.
3. The receiving session runs in `bypassPermissions` and the sender does not → the
   message is **held**. A session that never asks the operator for anything has no
   standing to ask the operator for this either.
4. `ask` → the message is **held**.
5. Otherwise → the message is **delivered**.

A held message waits for the deadline and is then **dropped**, not delivered late: the
context it carried may no longer be true, and a message that arrives after the
conversation moved on is worse than no message.

### The registry

A session appears in the registry only when it binds its inbox. The registry is
therefore a list of sessions that can be reached *now*, not a list of sessions that
once existed. A session that has not been seen for a while is reaped, because a session
that is gone but still registered is a session a message would vanish into.

Names are unique, and a prefix is accepted when it addresses exactly one session. A
prefix that addresses several is refused rather than guessed at: a message that might
have gone to the wrong session is worse than no message.

### Delivery

The receiving session reads its messages between its own tool calls, which is where a
peer expects them to land: the session is busy, it finishes what it is doing, and the
note is there when it next looks. The message is rendered with its sender attached,
because a note from a peer is a claim by that peer.

A message that arrives while the session is idle waits for its next turn. Phoenix does
not start a turn by itself, because a turn costs money and a model call: an idle
session is a session that is not doing anything, and waking it up on a stranger's
whim is not a decision the runtime should make on its own.

The receiving session's own inbound policy applies. A message that was held is
delivered when the operator decides so, through
`POST /api/sessions/messages/{message_id}/decision`.

### The isolation controls

Two controls narrow the feature, and both are honoured:

- `crossSessionInbound = "refuse"` drops inbound messages. From a project or local
  settings file the strictest value wins.
- Deny rules naming `send_message` and `list_agents` stop the session sending and
  listing. They are ordinary tool names, so the operator's existing deny list already
  works.

---

## 3. The session lifecycle

| Feature | Where |
|---|---|
| Name a session | `PUT /api/threads/{id}/name`, `--session-name` |
| List the reachable sessions | `GET /api/sessions/peers` |
| Read the message plane | `GET /api/sessions/messages` |
| Decide a held message | `POST /api/sessions/messages/{id}/decision` |
| Fork a session | `POST /api/threads/{id}/fork` |
| Read or set the mode | `GET`/`PUT /api/threads/{id}/mode` |
| List the modes | `GET /api/sessions/modes` |

A fork is a branch, not a move: the original keeps its own history and can still be
resumed unchanged. The fork records where it came from (`threads.forked_from`) and the
message it branched at (`threads.forked_at_message_id`).

---

## 4. The hook catalogue

The hook events now match Claude Code's catalogue. The names are the contract:

`SessionStart`, `SessionEnd`, `Setup`, `UserPromptSubmit`, `UserPromptExpansion`,
`Stop`, `StopFailure`, `SubagentStart`, `SubagentStop`, `TeammateIdle`, `TaskCreated`,
`TaskCompleted`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `PostToolBatch`,
`PermissionRequest`, `PermissionDenied`, `PreModelRequest`, `PostModelRequest`,
`PreModelSwitch`, `PostModelSwitch`, `PreCompact`, `PostCompact`, `Notification`,
`ConfigChange`, `CwdChanged`, `FileChanged`, `WorktreeCreate`, `WorktreeRemove`,
`InstructionsLoaded`, `MessageDisplay`, `Elicitation`, `ElicitationResult`.

`PostTurn` is kept, so a configuration written for the older catalogue still fires.

### Decision control

A hook blocks by printing:

```json
{"decision": "block", "reason": "the tests are failing"}
```

A hook adds context without deciding anything by printing:

```json
{"hookSpecificOutput": {"additionalContext": "the migration is done"}}
```

Only the events where blocking means something block: `PreToolUse`,
`UserPromptSubmit`, `Stop`, `SubagentStop` and `PreCompact`. A `PostToolUse` hook that
says "no" cannot un-run the tool.

The timeouts match the lifecycle each event belongs to: ten minutes for most events,
thirty seconds for the interactive ones, a second and a half for `SessionEnd` because
the process is on its way out.

A hook that fails is reported and the run continues. A broken hook is a configuration
problem, not a reason to lose the work.

---

## 5. What is deliberately not implemented

Naming these is part of the contract. A reader should not have to guess.

| Not implemented | Why |
|---|---|
| `auto` mode's *classifier* | Claude Code's auto mode asks a model to classify each call. Phoenix's auto mode uses the configured risk ceiling instead: the same shape, a different judge. The ceiling is operator-set and auditable, which a classifier is not. |
| Remote Control | Claude Code's Remote Control connects a session to a phone or a web client through Anthropic's servers. It is a transport, not a permission feature, and it needs a hosted service. |
| Channels | Pushing external events (CI results, chat) into a session needs an external event source. The inbound half — a session receiving a note from a peer — is implemented. |
| `/rewind` and checkpoint rewind | Phoenix has checkpoints (`refs/phoenix-checkpoints/`), but the *rewind* interaction, which restores the transcript as well as the tree, is a different feature. |
| The `auto` mode's account-plan gating | Claude Code enables `auto` only for some subscription plans. Phoenix has no subscription plans, so the mode is gated by the settings-file rule alone. |

---

## 6. The tests

| Area | Where |
|---|---|
| The modes, the resolution, the fold | `crates/compat/security/phoenix-trust/src/mode.rs` |
| The messaging policy | `crates/compat/security/phoenix-trust/src/messaging.rs` |
| The registry and the message plane | `crates/phoenix-storage/src/cross_session.rs` |
| The hook catalogue | `crates/plugins/governance/phoenix-hooks/src/lib.rs` |
