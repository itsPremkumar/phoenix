# Migration: Goose/Prime Agent removal

This is a breaking change. All Goose and Prime Agent naming, compatibility aliases,
and fallbacks have been removed in favour of Phoenix. Clients and configuration
must be updated as described below.

## Wire protocol

- JSON-RPC method names moved from `_goose/unstable/*` to `_phoenix/unstable/*`.
- Clients must update the method names they call; the old `_goose/unstable/*`
  names are no longer served.

## Types

The Goose-prefixed types have been renamed and the old names removed:

| Removed | Replacement |
| --- | --- |
| `GooseMode` | `PhoenixMode` |
| `GooseExtension` | `PhoenixExtension` |
| `GooseToolCall*` | `PhoenixToolCall*` |
| `GooseSessionNotification` | `PhoenixSessionNotification` |

Update imports and type references accordingly; there are no backward-compatible
aliases.

## Environment variables

- `GOOSE_CONTEXT_LIMIT` is replaced by `PHOENIX_CONTEXT_LIMIT`.
- `PRIME_AGENT_*` variables are replaced by `PHOENIX_*` equivalents.
- The old names are no longer read; set the `PHOENIX_*` names instead.

## Daemon and sockets

- The daemon binary name changed from `prime-agent.daemon` to
  `phoenix-agent.daemon`.
- Runtime socket paths changed from `prime-agent-*` to `phoenix-agent-*`.
  Update any scripts, clients, or service definitions that reference the old
  daemon name or socket paths.

## Theme

- The theme key `prime` is now `phoenix`. Update saved theme selections and any
  configuration that sets the theme.

## Note on identifiers

Model catalog IDs containing `goose-*` are retained and unchanged. These are
external identifiers, not part of the Goose/Prime Agent naming removal.
