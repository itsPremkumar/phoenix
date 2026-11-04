# The Agent Client Protocol (ACP)

ACP is how an *editor* talks to an *agent*. The editor is the client; Phoenix is the
agent. The editor creates a session, sends prompts, receives streamed updates, and
answers the permission questions Phoenix asks.

Phoenix implements ACP in [`crates/plugins/protocols/phoenix-acp/`](../../crates/plugins/protocols/phoenix-acp) and serves it
with `phoenix acp`.

## The transport

Newline-delimited JSON-RPC 2.0 over stdio. One JSON-RPC message per line, in both
directions. A request is answered by exactly one response; a notification is not
answered at all.

The reader and the writer are separate tasks, so a long-running prompt can keep
streaming updates while the client is still sending messages. The writer stops on an
explicit signal rather than on the channel closing, because the caller still holds a
sender.

## The method set

| Method | Direction | Purpose |
|---|---|---|
| `initialize` | client → agent | Negotiate the protocol version and capabilities. |
| `authenticate` | client → agent | Authenticate. Phoenix uses its own configuration. |
| `session/new` | client → agent | Start a session. |
| `session/load` | client → agent | Resume a session. |
| `session/prompt` | client → agent | Run a turn. |
| `session/cancel` | client → agent | Stop the running turn. |
| `session/list` | client → agent | List the sessions. |
| `session/delete` | client → agent | Delete a session. |
| `session/fork` | client → agent | Fork a session. |
| `session/close` | client → agent | Close a session. |
| `session/set_mode` | client → agent | Set the session's mode. |
| `session/update` | agent → client | Streamed progress. |
| `session/request_permission` | agent → client | Ask for a decision. |
| `elicitation/create` | agent → client | Ask the client to fill something in. |
| `fs/read_text_file` | client → agent | Read a file. |
| `fs/write_text_file` | client → agent | Write a file. |

A method Phoenix does not answer produces a `method not found` response, so a client is
never left waiting.

## The messages

### `initialize`

```jsonc
// request
{"protocolVersion": 1, "clientCapabilities": {"fs": {...}, "terminal": false},
 "clientInfo": {"name": "my-editor", "version": "1.0"}}

// response
{"protocolVersion": 1,
 "agentCapabilities": {
   "loadSession": true,
   "sessionCapabilities": {"list": {}, "delete": {}, "close": {}},
   "promptCapabilities": {"image": true, "audio": false, "embeddedContext": true}
 },
 "authMethods": [{"id": "phoenix-provider", "name": "Configure a provider"}],
 "agentInfo": {"name": "phoenix", "version": "0.1.0"}}
```

### `session/new`

```jsonc
// request
{"cwd": "/abs/path", "additionalDirectories": [], "mcpServers": []}

// response
{"sessionId": "thr_...", "modes": {"currentModeId": "auto", "availableModes": [...]}}
```

An ACP session **is** a Phoenix thread. `session/load` resumes it; `session/list` lists
the threads; `session/fork` copies a thread's messages into a new one; `session/delete`
removes it.

### `session/prompt`

```jsonc
// request
{"sessionId": "thr_...", "prompt": [
  {"type": "text", "text": "review the diff"},
  {"type": "image", "data": "<base64>", "mimeType": "image/png"},
  {"type": "resource", "resource": {"uri": "file:///a.rs", "text": "..."}}
]}

// response
{"stopReason": "end_turn", "usage": {"totalTokens": 120, "inputTokens": 80, "outputTokens": 40}}
```

`stopReason` is `end_turn`, `max_tokens`, `max_turn_requests`, `refusal` or `cancelled`.

### `session/update`

A notification, streamed as the turn happens:

```jsonc
{"sessionId": "thr_...", "update": {"sessionUpdate": "agent_message_chunk",
  "content": {"type": "text", "text": "I found two problems."}}}
```

The `sessionUpdate` values Phoenix emits are `user_message_chunk`, `agent_message_chunk`,
`agent_thought_chunk`, `tool_call`, `tool_call_update`, `plan`, `current_mode_update`,
`config_option_update`, `session_info_update` and `usage_update`.

A tool call looks like this:

```jsonc
{"sessionId": "thr_...", "update": {"sessionUpdate": "tool_call", "toolCall": {
  "toolCallId": "call_1", "title": "fs_read", "kind": "read", "status": "pending",
  "rawInput": {"path": "src/main.rs"}}}}
```

### `session/request_permission`

The agent asks the client:

```jsonc
// request
{"sessionId": "thr_...", "toolCall": {"toolCallId": "call_1", "status": "pending"},
 "options": [
   {"optionId": "allow_once", "name": "Allow once", "kind": "allow_once"},
   {"optionId": "allow_always", "name": "Allow for this session", "kind": "allow_always"},
   {"optionId": "reject_once", "name": "Reject", "kind": "reject_once"},
   {"optionId": "reject_always", "name": "Reject always", "kind": "reject_always"}
 ]}

// response
{"outcome": {"outcome": "selected", "optionId": "allow_once"}}
// or
{"outcome": {"outcome": "cancelled"}}
```

The four option kinds are fixed. The answer resolves the round-trip and the run
continues; a client that never answers leaves the call parked, exactly as it would in the
browser surface.

### `elicitation/create`

Elicitation is how an agent asks the client to *fill something in*, as opposed to a
permission request, which asks the client to *allow* something.

```jsonc
// request
{"mode": {"mode": "form", "scope": {"kind": "session", "sessionId": "thr_..."}},
 "message": "Which environment should this deploy to?",
 "schema": {"type": "object", "properties": {"env": {"type": "string"}}}}

// response
{"action": "accept", "content": {"env": "staging"}}
// or {"action": "decline"}  or  {"action": "cancel"}
```

The answer's *shape* says which request it answers: a permission answer has an `outcome`,
and an elicitation answer has an `action`. Phoenix's agent does not yet originate an
elicitation, but the protocol round-trip is implemented and exercised.

### `fs/read_text_file` and `fs/write_text_file`

These go through the **same path jail** as the `fs_read` and `fs_write` tools, so an
editor can only reach the configured workspace roots. A path outside them is refused, and
a read-only workspace refuses the write.

## The design

The protocol is separated from the work. The seam is the `AcpBackend` trait:

```rust
#[async_trait]
pub trait AcpBackend: Send + Sync + 'static {
    async fn create_session(&self, request: &SessionRequest) -> Result<SessionResponse, AcpError>;
    async fn load_session(&self, id: &str, request: &SessionRequest) -> Result<SessionResponse, AcpError>;
    async fn list_sessions(&self) -> Result<SessionListResponse, AcpError>;
    async fn delete_session(&self, id: &str) -> Result<(), AcpError>;
    async fn fork_session(&self, id: &str) -> Result<String, AcpError>;
    async fn close_session(&self, id: &str) -> Result<(), AcpError>;
    async fn prompt(&self, id: &str, blocks: Vec<ContentBlock>) -> Result<AcpEventStream, AcpError>;
    async fn cancel(&self, id: &str) -> Result<(), AcpError>;
    async fn read_text_file(&self, request: &ReadTextFileRequest) -> Result<String, AcpError>;
    async fn write_text_file(&self, path: &str, content: &str) -> Result<(), AcpError>;
}
```

The protocol layer knows nothing about threads, runs or providers. That is what makes it
testable: a scripted backend exercises the whole protocol — the dispatch, the streamed
updates, the permission round-trip — without a database, a provider or a sandbox. The
Phoenix binding lives in [`crates/hosts/phoenix-cli/src/acp.rs`](../../crates/hosts/phoenix-cli/src/acp.rs),
where the data is.

## What it does not do

* **It does not implement Goose's private extensions.** The `_goose/unstable/*` methods
  are Goose's own surface, not the protocol. Phoenix answers the standard methods.
* **It does not implement the terminal methods.** `terminal/create` and its siblings
  answer with a named error rather than a silent failure. Phoenix's own terminal is
  `exec_command`/`write_stdin`, which the tool layer exposes to the model.
* **It does not bypass the policy.** A turn that runs over ACP runs through the same tool
  registry, the same approvals and the same sandbox as a turn in the browser, and the
  client-driven file methods go through the same path jail.
