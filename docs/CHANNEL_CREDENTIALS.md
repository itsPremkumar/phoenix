# Channel credential storage

## Implemented contract

`POST /api/channels/{provider}/runtime-config` accepts the existing frontend request
shape, `{ "values": { ... } }`, for Telegram, Discord and Slack. Required field names
are allowlisted in `crates/phoenix-api/src/routes/parity/channels_ext.rs`. Secret values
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

## Rotation and recovery limits

The current implementation has no key identifier, key-rotation command, or automated
re-encryption migration. Preserve the exact key used for existing records. Replacing or
losing it makes those ciphertexts undecryptable. Before production use, Phoenix still
needs a versioned keyring/key identifier, a bounded decrypt-and-re-encrypt operation,
backup/restore procedures, and verified adapter-side decryption. The current write path
only encrypts and stores credentials; no running adapter currently consumes them.

The `channel_runtime` collection is an existing generic SurrealDB capability-ledger
collection, so this change adds fields to its record body and does not require a new
table migration. Existing records are preserved; legacy `credential_ref` records
continue to be accepted. There is not yet a migration from legacy external credential
references into encrypted values.

## Separate unresolved credential endpoint

`POST /api/credentials/submit` in `crates/phoenix-api/src/routes/operations.rs` is a
different, generic credential-request surface. Its current implementation resolves
the submitted secret and discards the result while it may mark a request supplied.
It is not backed by the encrypted channel storage described above and must not be
considered a functional credential vault. This endpoint needs its own owner-aware,
SurrealDB-backed vault integration before callers rely on its `stored` response.

## Verification status

This implementation is source-written only. It has not been compiled, tested, or
exercised against SurrealDB or the frontend. The route still needs encryption/decryption
unit coverage, owner-isolation and conflict tests, key-missing/malformed cases, masked
value reuse checks, a SurrealDB round-trip test, and a frontend-to-backend configuration
flow test before it can be called verified.
