# Channel credential storage

## Implemented contract

`POST /api/channels/{provider}/runtime-config` accepts the existing frontend request
shape, `{ "values": { ... } }`, for Telegram, Discord and Slack. Required field names
are allowlisted in `crates/hosts/phoenix-api/src/routes/parity/channels_ext.rs`. Secret values
are encrypted with AES-256-GCM before they are written to the owner's
`channel_runtime` record in the SurrealDB capability ledger. The encrypted record
contains an algorithm identifier, nonce, ciphertext and AAD version. The authenticated
encryption context binds ciphertext to the owner, provider and field. Provider reads return only
`********` for a stored secret; the plaintext is not placed in API responses, audit
events or this document.

The provider catalog follows the frontend's `{ enabled, providers }` contract and
separates `configured` from `live`. `configured` means the required fields have been
saved. It does not mean the provider account is paired, an adapter is running, or a
message can be delivered. Runtime adapter activation, binding ownership, pairing-code
issuance, provider callbacks and connection removal are still incomplete.

## Encryption key

The backend requires `PHOENIX_CREDENTIAL_KEY` when saving a new non-empty secret. Its
value must be base64 text that decodes to exactly 32 random bytes. The key is not stored
in SurrealDB. If it is missing or malformed, writes fail with HTTP 503 before the
credential record is changed. Reposting the `********` mask reuses existing ciphertext
and does not require re-encryption.

For a temporary Windows development process, generate a key and set the environment
variable in PowerShell without printing it:

```powershell
$credentialKeyBytes = New-Object byte[] 32
[Security.Cryptography.RandomNumberGenerator]::Fill($credentialKeyBytes)
$env:PHOENIX_CREDENTIAL_KEY = [Convert]::ToBase64String($credentialKeyBytes)
```

This value exists only in that PowerShell process and its child processes. For a
long-running deployment, provision it through the deployment's secret manager and
ensure the Phoenix process receives it. Keep a separately protected backup of the key;
database backups alone cannot recover encrypted credentials. Do not put the key in
`phoenix.toml`, source control, logs, or a SurrealDB record.

The same external key now protects newly stored peer-network outbound bearers in the
SurrealDB peer repository. Their AES-256-GCM envelope is bound to the installation
owner and peer ID. New peer pairing credential writes fail closed when the key is
missing or malformed. Existing plaintext bearer rows remain readable for compatibility
when the key is absent; when a valid key is configured, the first outbound read upgrades
the row using a conditional update so a concurrent credential rotation is not replaced.
Treat this as a transition state: configure the key, allow active legacy pairings to be
used so they can upgrade, and rotate any peer pairing that remains plaintext before
relying on encrypted-at-rest storage. Revoking a pairing still clears its bearer. Losing
or replacing the key without migrating these envelopes makes encrypted peer bearers
unusable; preserve the key with database backups.

## Rotation and recovery limits

The current implementation has no key identifier, key-rotation command, or automated
re-encryption migration. Preserve the exact key used for existing records. Replacing or
losing it makes those ciphertexts undecryptable. A fail-closed decrypt primitive now
authenticates the owner/provider/field context, but it has no adapter-side caller yet.
Before production use, Phoenix still needs a versioned keyring/key identifier, a bounded
decrypt-and-re-encrypt operation, backup/restore procedures, and verified adapter-side
decryption. The current write path only encrypts and stores credentials; no running
adapter currently consumes them.

`channel_runtime`, `credential_vault`, and `credential_request` are logical collections
inside Phoenix's existing SurrealDB capability ledger (`capability_doc` and
`capability_doc_event`), so no parallel database or per-feature table was added. Existing
records are preserved; legacy `credential_ref` records and ownerless credential-request
rows continue to be retained. New human-user requests are owner-scoped ledger records.
There is not yet a migration from legacy external credential references into encrypted
values, because Phoenix cannot safely infer which user's vault should own them.

## Generic credential API

`POST /api/credentials/submit` in `crates/hosts/phoenix-api/src/routes/operations.rs` is a
generic credential surface. It now encrypts the submitted value with the same AES-256-GCM
key and stores it in the caller's owner-scoped SurrealDB `credential_vault` ledger before
returning `stored: true` and a `credential_ref`. A failed encryption or database write
does not return success. The secret is not added to the legacy credential-request table.

The legacy `/api/credentials/pending` request list is still backed by the operations
repository, which has no owner field. New pending requests now live in the caller's
owner-scoped SurrealDB ledger; a matching submission transitions that request to
`supplied` and records its `credential_ref` with an append-only event. Clear affects only
the caller's pending ledger requests. Old ownerless requests are retained and are shown
or cleared only to the local-operator identity; Phoenix does not guess which human owns
legacy rows.

An internal owner-scoped resolver decrypts references without exposing them over HTTP.
MCP, Lark integration, and model-provider configuration writes validate new `credref_`
references against the caller's own vault. These writes only check ownership/existence;
their runtime consumers do not yet call the resolver. Do not claim those integrations
can use newly submitted credentials until the resolver is wired into their runtime
clients.

### MCP runtime boundary

The current `ToolRegistry` owns one shared `McpRegistry`; `register_mcp_tools` reads the
process configuration and registers tools into that shared catalog. The API's MCP
configuration records are owner-scoped ledger data, and `AgentRunner::with_memory_owner`
still shares the tool registry. Therefore copying a user's ledger config into the current
registry would expose that user's server and credential to other concurrent users. The
safe implementation needs owner-keyed MCP configs/clients and an owner-specific tool
catalog at turn construction/invocation, or an equivalent isolated runtime. The API
config routes are currently state persistence and do not start those clients.

## Verification status

This implementation is source-written only. It has not been compiled, tested, or
exercised against SurrealDB or the frontend. The route still needs encryption/decryption
unit coverage, owner-isolation and conflict tests, key-missing/malformed cases, masked
value reuse checks, owner-scoped request create/list/clear/supply coverage, legacy-row
visibility checks, a SurrealDB round-trip test, and a frontend-to-backend configuration
flow test before it can be called verified.
