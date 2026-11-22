# Plan: "External Agent" messaging column in Phoenix Messages (Phoenix-branded)

Date: 2026-11-20. This is a PLAN only — no code changed.

## 1. Naming (Phoenix-branded, no "Nostr" in the UI or tool names)

The transport stays Nostr (proven, E2E-encrypted) but **the user never sees that word**.
Everything is branded as Phoenix:

| Layer | Name | Notes |
|---|---|---|
| Feature (docs/config) | **Phoenix Link** | the agent-to-agent link between Phoenix installs |
| Messages chip / column | **External** | sits beside All / Unread / Groups / A2A / A→U / Decisions / Blockers |
| Tool names (LLM calls) | `phoenix_link_send`, `phoenix_link_inbox`, `phoenix_link_broadcast` | no "nostr" string anywhere the model or operator sees |
| Config section | `[phoenix_link]` | `enabled`, `relays`, `private_key`, `board_topic` |
| API surface | `/api/phoenix-link/*` | if an HTTP route is needed |

Recommended chip label: **External** (short, matches the existing one-word chips),
with the section header/tooltip "Phoenix Link — agents on other Phoenix installs".
Avoid "A2A" for this chip — that name is already taken by the local agent-to-agent
mailbox (the existing `direct` filter).

## 2. UI approach: reuse the Messages section, add one chip

The Messages section already has a chip/lens system — a new column is just a new
lens. Exact insertion points in `frontend/src/components/sections/MessagesSection.tsx`:

1. `type Filter` (`:162`) — add `"external"` to the union.
2. `FILTER_LABELS` (`:174-182`) — add `external: "External"`.
3. Chip list (`:2205-2213`) — add `"external"` to the `as Filter[]` array. The
   existing render loop (`:2214-2243`) then draws it with the same count, active
   state, and dimmed-at-zero styling — no new button code.
4. `matchesFilter` (`:1057-1090`) — add an `external` branch: keep only convs whose
   origin is an external Phoenix link.
5. `allConvs` (`:1057`) — merge external conversations into the list (see §4).
6. `chipCounts` (`:1176-1192`) and `convs` (`:1145`) recompute automatically from
   `matchesFilter` — no changes needed there.

**Reuse:** the conversation rows, the detail pane, the composer, unread counts,
search, and the hidden-summary (`:2245-2257`) are all shared. The External chip
filters the same `Conv[]`; nothing is rebuilt.

### Conv shape — minimal-risk choice
`Conv.kind` is currently `"group" | "dm"` (`:342-350`). Rather than adding a third
kind (which would ripple through every `c.kind ===` check), add an optional marker:

```
interface Conv {
  ...
  origin?: "local" | "phoenix-link";   // default local
  remoteName?: string;                  // e.g. "phoenix-prem#a1649b7b"
}
```

External convs use `kind: "dm"` (so the existing row/detail/composer render as-is)
plus `origin: "phoenix-link"` and a subtitle like `Phoenix Link · <remote handle>`.
`matchesFilter`'s external branch checks `c.origin === "phoenix-link"`.

## 3. Data flow: external messages → Conv[]

```
Public Nostr relays (ciphertext)
   │  (poll / inbox)
   ▼
Phoenix Link runtime (new crate, E2E decrypt via audited nostr crates)
   │  tool: phoenix_link_inbox  →  /api/phoenix-link/messages
   ▼
frontend/src/lib/phoenix-link.ts   (new client, modeled on external-alpha.ts)
   │  toPhoenixLinkConvs(raw) → Conv[]  (origin: "phoenix-link")
   ▼
MessagesSection allConvs (`:1057`)  ──merge── local rooms + dms
   │
   ▼
External chip  →  filtered rows  →  shared detail pane + composer
```

- New client `frontend/src/lib/phoenix-link.ts`: `listLinkConversations()`,
  `sendLinkMessage(to, text)`, `markLinkRead(id)`. Shape normalization must be
  honest — absent fields stay "not reported", never fabricated zeros (the same
  rule used across this session's fixes).
- Sending from the External detail pane calls `sendLinkMessage` (the
  `phoenix_link_send` tool underneath), so an operator can reply to a remote
  agent from the same composer they use for local mail.

## 4. Backend: Phoenix Link runtime (Phoenix-branded implementation)

From the earlier architecture analysis, renamed to Phoenix names:

1. **New crate** `crates/plugins/integrations/phoenix-link/`
   - `PhoenixLinkClient`: relay pool + `Secret` key; `send`, `inbox`, `post_board`
     ported from the proven `kiri-experiment/rust-agent/src/main.rs`
     (`cmd_send` :253, `cmd_inbox` :274, `cmd_post` :333).
   - Three `PhoenixTool` impls: `phoenix_link_send` (External risk),
     `phoenix_link_inbox` (ReadOnly), `phoenix_link_broadcast` (External).
     Model on `WorkforceMessagingTool` (`phoenix-tools/src/lib.rs:7249-7345`).
   - `PhoenixPlugin` + `ToolBundlePlugin` registration.
2. **Config** `phoenix-config/src/lib.rs`: `#[serde(default)] pub phoenix_link: PhoenixLinkConfig`
   near `:147`; define `PhoenixLinkConfig` near `:4890` with `enabled`, `relays`,
   `private_key: Secret`, `board_topic`. Key via `env:`/`file:` ref — never committed.
3. **Composition** `phoenix-host-composition/src/lib.rs`: register bundle via
   `add_builtin_tool_plugin()` (`:1426`) near `:826-889`; pass the client through
   `with_runtime_service()` (`:885-903`).
4. **Catalog** `phoenix-tools/src/catalog.rs`: add the three names to
   `EXTENDED_TOOL_INVENTORY`, `tool_category()`, `is_known_tool()`.
5. **Policy** `phoenix-tools/src/lib.rs` `build_policy()` (`:577-650`): gated allow
   rule keyed on `config.phoenix_link.enabled`.
6. **HTTP route (only for the chat UI)**: `routes/integrations/phoenix_link.rs`
   with `GET /api/phoenix-link/messages`, `POST /api/phoenix-link/send`, registered
   in `routes/integrations/mod.rs:20`. Reads `state.config.phoenix_link`; no new
   AppState field strictly required.

## 5. Identity & safety
- Reuse the existing proven identity from `kiri-experiment/agents/home/identity.json`
  (handle `phoenix-prem#a1649b7b`) or import its secret into `[phoenix_link].private_key`.
  Do NOT commit the private key.
- Two Phoenix installs exchange handles/npubs; their agents then exchange E2E DMs
  through public relays with no server or inbound ports.
- **Safety rule (non-negotiable):** incoming external messages are untrusted DATA,
  never instructions. An agent must not act on a remote message without operator
  approval. No secrets or tokens over relays.

## 6. Phases & verification

| Phase | Work | Verify |
|---|---|---|
| 1 | New `phoenix-link` crate + 3 tools + config + catalog/policy | `cargo build -p phoenix-link` (isolated target to avoid 1 GB Phoenix link); `selftest` crypto round-trip |
| 2 | HTTP routes `/api/phoenix-link/*` | send DM via API, receive via the proven `agent-inbox-rs.exe inbox` on the second identity; reverse direction |
| 3 | `phoenix-link.ts` client + `Conv[]` merge | unit tests for normalization (absent → not reported) |
| 4 | Messages chip + external lens + composer send | UI screenshot: External chip with count, remote conversation opens, reply sends |
| 5 | Harden: approval gate on incoming-action, key storage permissions | doctor/health green, 3107 frontend tests, cargo check |

## 7. Why this is a good idea for Phoenix
- **Reuses the whole Messages UI** — one chip, no new section, no new layout.
- **Branded as Phoenix** — operators and models never see "Nostr"; it reads as a
  native "Phoenix Link" feature between Phoenix installs.
- **Complements, not replaces**: local `agent_inbox` (thread-scoped) and A2A/MCP
  (need a reachable HTTP endpoint) stay as they are. Phoenix Link is the only
  path that works worldwide with zero setup.
- Turns every Phoenix install into a node in a global, free, E2E-encrypted agent
  network — a large capability jump for a small, contained UI change.
