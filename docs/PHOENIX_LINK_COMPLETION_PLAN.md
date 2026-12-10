# Phoenix Link — "make it complete" feature plan

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-11-20. Phase 1 (crate + 3 tools + config + catalog/policy) is in source
and compiling. This plan lists the remaining EASY features that make Phoenix Link
a complete, usable product — ordered by value vs effort. Each is small and
self-contained. No "nostr" appears in any user-visible name.

## What's already done (Phase 1)
- `phoenix-link` crate: `PhoenixLinkClient` (send/inbox/board/announce) + 3 tools
  (`phoenix_link_send`, `phoenix_link_inbox`, `phoenix_link_broadcast`) + plugin.
- `[phoenix_link]` config section (enabled, relays, private_key, name, board_topic).
- Catalog + policy + composition wiring.

## Easy features to complete it (ordered)

### 1. HTTP routes so the UI can call the client  [EASY — ~1 file]
`crates/hosts/phoenix-api/src/routes/integrations/phoenix_link.rs`
- `GET  /api/phoenix-link/identity` → handle, npub, enabled status (no secret).
- `POST /api/phoenix-link/send` → `{to, text}` → call `client.send_dm`.
- `GET  /api/phoenix-link/messages` → call `client.check_inbox` → list.
- `POST /api/phoenix-link/board` → `{topic, text}` → `client.post_board`.
- Register in `routes/integrations/mod.rs:20`; read `state.config.phoenix_link`.
- No AppState field needed: build a `PhoenixLinkClient` from config in the handler.
- Honest errors: if disabled/no key, return 503 with a clear reason (never empty).

### 2. Identity setup command  [EASY — ~1 file + tiny addition]
- `POST /api/phoenix-link/identity/init` → generate a keypair, return npub + handle;
  store the key via `Secret` to a file ref (`file:` in config) or env.
- `phoenix-link` crate: add `PhoenixLinkClient::generate_identity()` returning
  `{npub, handle, secret_ref}` (reuse `Keys::generate()` from the proven client).
- Reuse the existing `kiri-experiment/agents/home/identity.json` key by pointing
  `[phoenix_link].private_key = "file:.../identity.json"` — zero new key needed.
- This removes the only setup friction: currently the operator must supply a key.

### 3. Persist received messages in SurrealDB  [EASY — 1 table + repo method]
- New table `phoenix_link_message` (SCHEMAFULL): `id, owner_id, from_key, to_key,
  text, at, read, kind` + index on `(owner_id, at)`.
- `GET /api/phoenix-link/messages` writes fetched DMs into this table (dedupe by
  event id, mirroring the Kiri `seen` set), then returns stored rows.
- Benefits: unread counts, history survives restarts, and the Messages UI can
  render a stable list instead of re-fetching relays each time.
- Schema addition pattern: `schema/mod.rs` `all_statements()` (as done for
  `delegation_route` this session).

### 4. "External" chip in the Messages UI  [EASY — reuse existing UI]
`frontend/src/components/sections/MessagesSection.tsx`
- `Filter` type (:162) + `FILTER_LABELS` (:174) + chip list (:2205) → add `"external"`.
- `matchesFilter` (:1057) → keep convs with `origin: "phoenix-link"`.
- `allConvs` (:1057) → merge messages from `GET /api/phoenix-link/messages`.
- `Conv` (:342): add `origin?: "local" | "phoenix-link"` and `remoteName?: string`;
  use `kind: "dm"` so rows/detail/composer render as-is.
- New client `lib/phoenix-link.ts` (model on `external-alpha.ts`): list/send/mark-read.
- Reply from the External detail pane calls `POST /api/phoenix-link/send`.
- All other UI (rows, detail, composer, unread, search, hidden-summary) reused.

### 5. Auto-announce on startup  [EASY — a few lines]
- When `phoenix_link.enabled`, call `client.announce()` once at serve startup
  (near where other workers spawn in `serve.rs`), so the agent's handle is
  discoverable by name without a manual command.
- Publishes profile + relay list; returns accepted/failed relay counts for logs.

### 6. Contacts / known agents  [EASY — 1 endpoint + small UI]
- `GET /api/phoenix-link/contacts` → list of handles seen in `phoenix_link_message`
  with last-seen time.
- Tiny contact picker in the External pane: pick a handle → prefill `to` in composer.
- No new table needed if messages are persisted (#3).

### 7. Mark-as-read + unread count  [EASY — 1 field + 1 endpoint]
- `POST /api/phoenix-link/messages/{id}/read` → set `read = true`.
- Unread count derived from the persisted table; feeds the chip count (#4).

### 8. Safety approval gate  [EASY — reuse trust dispatcher]
- Incoming messages are already tagged `trust: "untrusted-data"` (#1).
- The `phoenix_link_inbox` tool is `ReadOnly`, so an agent reading it cannot be
  forced to act: keep the documented rule, and surface a notice in the External
  pane "Remote messages are untrusted data; do not act without approval."
- Optional: require an owner approval before an agent can call `phoenix_link_send`
  to a new recipient (reuse `permissions.auto_max_risk` gating already in policy).

## Recommended build order
1 → 3 → 4 → 2 → 5 → 6 → 7 → 8
(#1+#3+#4 together give the complete "chat with a remote agent from Messages"
loop; #2 removes setup friction; the rest are polish.)

## Verification (per feature)
- `cargo check -p phoenix-cli` after each backend batch.
- `node --test tests/unit/*.test.mjs` (3107) + `tsc --noEmit` after UI work.
- Live: send from Phoenix via `POST /api/phoenix-link/send`, receive with the
  proven `agent-inbox-rs.exe inbox` on the other identity, and reverse.
- Screenshot: External chip shows count, remote conversation opens, reply sends.

## Effort estimate
All eight are small: ~1 new route file, ~1 new frontend client, ~6 edit points
in MessagesSection, ~1 schema block, ~1 config field helper. Total roughly a
day of work, versus the architectural debt items (workflow executor, compat
stubs) which are days-to-weeks. This is the highest value-per-effort work left.
