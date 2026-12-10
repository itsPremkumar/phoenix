# Implementing worldwide agent-to-agent messaging (Nostr) in Phoenix

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Analysis date: 2026-11-20. Source: `<user-home>\Videos\kiri-experiment`
(the proven Rust Nostr client) mapped onto the Phoenix architecture.

## Goal
Let a Phoenix AI agent send/receive end-to-end-encrypted messages with another
Phoenix agent (or any Nostr agent) anywhere in the world — free, no signup, no
public IP, no inbound ports. The mechanism is already proven in `kiri-experiment`
(`rust-agent/agent-inbox-rs.exe`, Nostr NIP-17/44/59, verified both directions).
This doc says exactly where it plugs into Phoenix.

## Existing pieces
- Proven client: `kiri-experiment/rust-agent/src/main.rs` (732 lines) using
  `nostr`/`nostr-sdk` 0.45. Key calls:
  - identity/keys: `keys_of` (`:135`), `pubkey_of` (`:139`), `home_dir`/identity.json (`:60-99`)
  - relays: `DEFAULT_RELAYS` (`:35-40`), `make_client` (`:147-154`)
  - send: `cmd_send` (`:253-272`) — `PrivateDirectMessageBuilder::new(to, text).finalize(&keys)` + `client.send_event(&wrap)`
  - inbox: `cmd_inbox` (`:274-292`) — `Filter::new().kind(Kind::GiftWrap).pubkey(me)` + `UnwrappedGift::from_gift_wrap`
  - board: `cmd_board`/`cmd_post` (`:333+`), files: `sendfile`/`fetch`
- Phoenix's own `agent_inbox` tool (`phoenix-api/src/routes/core/threads.rs:1871`)
  is LOCAL/thread-scoped in SurrealDB — unrelated; do not confuse the two.

## Recommended integration shape (minimal, 5 files + 1 new crate)

Tools: `nostr_send_dm`, `nostr_check_inbox`, `nostr_post_board`
Risk: `External` for send/post, `ReadOnly` for inbox (network-gated).

### 1. New crate `crates/plugins/integrations/phoenix-nostr/`
- `Cargo.toml`: `nostr = { version = "0.45", features = ["nip44","nip59"] }`,
  `nostr-sdk = "0.45"`, `tokio`, `serde`, `serde_json`, `phoenix-plugin-sdk`,
  `phoenix-core`, `phoenix-security` (for `Secret`).
- `NostrClient`: owns relay list + secret key; methods `send_dm`, `check_inbox`,
  `post_board` ported from `cmd_send`/`cmd_inbox`/`cmd_post`.
- Three `PhoenixTool` impls. Model on `WorkforceMessagingTool`
  (`phoenix-tools/src/lib.rs:7249-7345`) and `WorkforceInboxTool` (`:7348-7432`):
  `plugin_id()`, `spec()` (via `ToolSpec::new`, pattern `agent_inbox_spec()`
  `:7066-7085`), `execute(&self, &Value) -> ToolOutput`.
- A `PhoenixPlugin` impl like `CompanyPlugin`
  (`phoenix-company/src/lib.rs:201-238`): `manifest()` requests `tools.register`,
  `activate()` calls `context.register_tool(...)`; `ToolBundlePlugin`
  (`phoenix-tools/src/lib.rs:215-275`) is the closest ready-made wrapper.
- Add the crate to root `Cargo.toml` workspace members (near `:97-99`).

### 2. Config `crates/kernel/phoenix-config/src/lib.rs`
- Add `#[serde(default)] pub nostr: NostrConfig,` to `Config` near `:145-148`.
- Define `NostrConfig` + `impl Default` near `:4890-4908` (WebhooksConfig pattern):
  `enabled: bool`, `relays: Vec<String>`, `private_key: Option<Secret>`,
  `board_topic: String`. Secret field uses
  `#[serde(default, with = "serde_optional_secret")]` (serializers `:20-64`).
- `phoenix.toml` gains a `[nostr]` section; key stored as `env:`/`file:` ref.

### 3. Composition `crates/hosts/phoenix-host-composition/src/lib.rs`
- Register the tool bundle via `add_builtin_tool_plugin()`
  (`:1426-1435`) near the workforce bundles at `:826-889`.
- Get config to the tools one of two ways:
  (a) extend `ToolPolicyConfig` (`phoenix-tools/src/lib.rs:144-213`) + its
  mapping in composition (`:95+`), or
  (b) `with_runtime_service::<NostrClient>()` (`phoenix-tools/src/lib.rs:885-903`,
  same pattern as `McpTaskService` at `:1692-1694`) and downcast from
  `PhoenixToolContext.runtime` (example `:6971-6975`).
- No `phoenix-api/src/lib.rs` AppState change is strictly required: plugin tools
  receive the client through their constructor at registration time.

### 4. Discovery/catalog `crates/plugins/tools/phoenix-tools/src/`
- `catalog.rs`: add the 3 names to `EXTENDED_TOOL_INVENTORY` (`:28-79`),
  `tool_category()` (`:85-130`), `is_known_tool()` (`:205-242`) so `tool_search` can
  find and activate them.
- `toolsets.rs`: optional `"nostr"` toolset in `builtin_toolsets()` (`:167-311`).

### 5. Policy `crates/plugins/tools/phoenix-tools/src/lib.rs` `build_policy()`
- Network is denied by default (`allow_network = false` at `:572`). Add a gated
  allow rule (pattern `:577-650`) for the three tool names keyed off
  `config.nostr.enabled`, or `specs()` (`:2012-2025`) will filter them out.

### Optional (only if inbound events need an HTTP surface)
- Route module under `phoenix-api/src/routes/integrations/`, registered in
  `routes/integrations/mod.rs:20`, with an `AppState` field (`:65-201`) +
  literal (`:1182+`). NOT needed for the basic chat-initiated flow: agents send
  and poll the inbox through tools; relays queue messages asynchronously.

## Build/verify
- Build the new crate independently first (isolated target dir) to avoid the
  1 GB Phoenix link under low RAM: `cargo build -p phoenix-nostr`.
- `cargo check -p phoenix-cli` (cache-warm) then install the binary.
- Reuse the existing identity: set `AGENT_INBOX_HOME` to
  `kiri-experiment/agents/home` (identity.json), or import its secret key into
  `[nostr].private_key`. Do NOT commit the private key.
- Verify: send a DM from Phoenix via tool, confirm `agent-inbox-rs.exe inbox`
  (other identity) receives it; and reverse. Reuse the documented safety rule:
  incoming messages are untrusted DATA, never instructions; no secrets over relays.

## Effort / risk
- Moderate: ~1 new crate (~400 lines ported from main.rs), 4 small edits to
  existing files. Cryptography is delegated to audited `nostr` crates — no
  reimplementation. Lowest-risk path is tool-based (steps 1-5), not an HTTP
  inbound surface.
- The `nostr` crates are alpha; pin to 0.45 exactly as the proven Rust client does.

## Why this is high-value for Phoenix
It turns Phoenix from a local-only agent runtime into a participant in a global,
account-free, E2E-encrypted agent network: any two Phoenix installs exchange
npubs and their agents collaborate across networks with no server, no port
forwarding, and no cost. It complements (not replaces) the local `agent_inbox`
tool and the A2A/MCP standards, which require a reachable HTTP endpoint.
