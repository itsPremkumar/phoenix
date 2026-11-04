# Peer connection invites

Phoenix exposes the Alpha connection-string contract through the existing peer
network API. The frontend owns preview and paste UX; the Rust API owns parsing,
endpoint safety, authorization, expiry, pairing, and replay decisions.

## API contract

`GET /api/peer-network/invite` accepts `include_secret=true|false` (defaults to
`true`) and `ttl_seconds=1..86400` (defaults to 900 seconds / 15 minutes). The
response contains the `alpha://connect?...` URI and the frontend's
`includes_pairing_code`, `single_use`, `epoch`, `expires_at`, `summary`, and
`note` fields. The bearer code exists only inside a full invite URI; the summary
never returns it separately. When API authentication is enabled, only owners and
administrators can request a credential-bearing invite. Address-only invites
omit both `k` (the code) and `ep` (the replay epoch).

`POST /api/peer-network/invite/redeem` accepts `{ "invite": "alpha://connect?..." }`
and optional `expected_agent_id`. It rejects malformed, duplicate, or unknown
fields; unsupported versions; missing credentials; expired invites (with
Alpha's 300-second clock-skew allowance); and endpoints rejected by Phoenix's
existing peer endpoint/SSRF policy. It then invokes the same outbound pairing
workflow used by manual endpoint + code pairing, including identity pinning and
local SurrealDB persistence.

Manual pairing requests that do not contain `invite_epoch` retain their current
behavior. If an epoch is present, the issuer validates the active pairing code
before attempting to advance the replay watermark. Replayed epochs return an
Alpha-shaped rejected pairing response and do not pair the peer.

## SurrealDB state and concurrency

No new table or external database is introduced. The replay guard uses the
existing owner-scoped capability ledger, backed by the primary SurrealDB store:

| Ledger collection | Record | Fields |
|---|---|---|
| `peer_invite_state` | `issuer` | `minted_epoch`, `consumed_epoch` |

Each mint and successful consumption updates the versioned capability record
and appends a matching ledger event in one SurrealDB transaction. Optimistic
version checks retry bounded concurrent updates. The next minted value is one
greater than both stored watermarks; a received high epoch therefore cannot make
Phoenix mint a lower local epoch later. A repeated or lower epoch is refused.

Events are `peer_invite_epoch_minted`, `peer_invite_epoch_consumed`, and
`peer_invite_epoch_replayed`; they contain numeric epochs and peer identifiers,
never the pairing code. The new ledger record is additive and uses the existing
schema, so no table migration is required. Existing records and invite codes are
not rewritten by this feature.

## Recovery and operational notes

- Back up Phoenix's SurrealDB datastore before database maintenance, as for
  other capability-ledger state.
- If the watermark record is malformed or unavailable, epoch-bearing pairing
  fails closed. Check the `peer_invite_state/issuer` ledger record and its event
  history before taking recovery action.
- Do not lower or delete `consumed_epoch` to make an invite reusable. Ask the
  operator to mint a fresh invite instead; reducing the watermark would revive
  previously shared credentials.
- If restoring a datastore backup, treat invites issued after the backup time as
  uncertain. Rotate pairing credentials and create new invite strings before
  resuming peer pairing.
- Source regression and SurrealDB integration tests are present, but remain
  uncompiled and unrun in the current source-only implementation phase.

## Implementation locations

- URI grammar and ledger CAS: `crates/hosts/phoenix-api/src/routes/parity/peer_invite.rs`
- HTTP handlers and peer pairing integration: `crates/hosts/phoenix-api/src/routes/parity/peer_network.rs`
- Active invite code lookup: `crates/phoenix-storage/src/peer_repository.rs` and
  `crates/platform/storage/phoenix-storage-surrealdb/src/peer_repository.rs`
- API response and epoch integration coverage: `crates/hosts/phoenix-api/src/routes/parity/peer_invite.rs`
  and `crates/hosts/phoenix-api/tests/surreal_peers.rs`
