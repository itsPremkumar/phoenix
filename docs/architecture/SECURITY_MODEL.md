# Security model

## Overview and purpose

Phoenix is a self-hosted platform: the operator owns the machine and the data.
Its security model is therefore about (a) keeping everything local by default,
(b) isolating multiple owners inside one instance, (c) gating consequential
agent actions, and (d) containing tool execution. This document separates what
is enforced from what is policy or convention.

## Trust boundaries

| Boundary | Trusted? | Enforcement |
|---|---|---|
| Operator machine / process | Trusted | OS account |
| In-process linked plugins | Trusted code | No sandbox; failure containment only |
| External process plugins | Semi-trusted | SHA-256 catalog pin, process-group containment, `Privileged` risk floor |
| MCP servers | Configurable (`full` / `untrusted`) | Tool registry risk, approvals |
| Tool execution | Untrusted effects | Permission policy, approvals, optional OS sandbox |
| Model providers | External | API key via env name; prompts leave the machine only to the chosen provider |
| SurrealDB server | External service | `ws://` loopback by default; `wss://` + credentials for non-loopback |
| HTTP clients | Untrusted | Bearer/cookie auth, RBAC, owner scoping, Origin check |

## Authentication and authorization

- Bearer token or HttpOnly session cookie (`authenticate`,
  `phoenix-api/src/lib.rs:1340-1526`); cookie-authenticated mutations require an
  Origin check.
- RBAC plus per-resource ownership authorization (`ownership::check`).
- Voice WebSocket upgrades use short-lived voice-session tickets.
- Unknown `/api/*` paths return 401 when unauthenticated rather than falling
  through to the SPA.
- The browser shell (HTML/JS/CSS) is intentionally unauthenticated and carries
  no operator data.

## Secrets

- Config stores **names** (`api_key_env = "OPENROUTER_API_KEY"`), never values.
- Values live in `.env` (gitignored) or OS keyring; `phoenix-security` resolves
  `env:` / `file:` references, scans for secrets and redacts.
- Tracked templates must stay blank; invariant I5 and the parity gate enforce it.
- No committed secrets were found in this audit.

## Agent action governance

- Tool risk classification and permission policy.
- Human approval parking for gated calls.
- Pre/post tool and turn hooks (`phoenix-hooks`, 34 events, shell allowlist).
- Governance plugin: e-stop, immutable audit trail, side-effect journal,
  self-repair.
- Decisions plugin: tool-decision cache with off/shadow/live modes.
- Budgets (tokens, cost, steps, tools, wall clock) across the parent/child tree.

## Sandboxing

`phoenix-sandbox` provides OS-enforced containment: Linux `bwrap`, macOS
seatbelt, Windows job object / restricted token, with a policy, scope,
backend detection and denial classification. A sandbox network proxy and an
outbound proxy exist in `phoenix-sandbox-proxy` and `phoenix-outbound-proxy`.
Sandboxing is configurable and may be disabled (the production reference
profile disables it by default and relies on approvals plus a read-only
workspace).

## Storage isolation

Production signs in to SurrealDB as root, which bypasses table permissions.
Isolation is enforced by owner-scoped repositories binding the configured
owner in every query; only 20 reviewed tables keep owner predicates as
defense-in-depth. Tests cover cross-owner access in `owner_scope.rs` and
`permissions.rs`.

## Supply chain

- `deny.toml`: advisories with an empty ignore list, yanked denied, wildcard
  dependencies denied, licenses allowlisted, SurrealDB BUSL clarified.
- `cargo audit` and `cargo deny check` run in CI.
- Git dependencies are pinned by exact revision; `Cargo.lock` is committed.
- Third-party GitHub Actions are mostly SHA-pinned; `actions/checkout`,
  `setup-node` and `upload-artifact` remain tag-pinned (acknowledged in
  `SECURITY.md`).

## Unsafe Rust

The current tree contains 72 unsafe sites in 8 crates (75 literal occurrences
including 3 `unsafe extern`), all at OS/FFI boundaries (`phoenix-sandbox` 22,
`phoenix-agent-types-platform` 15, `phoenix-outbound-proxy` 15,
`phoenix-computer` 7, `phoenix-unified-exec` 7, `phoenix-security` 3,
`phoenix-supervisor` 2, `phoenix-agent-types` 1). 158 files declare
`#![forbid(unsafe_code)]`. Every unsafe block must carry a `SAFETY:` comment and
live behind a tested safe API.

## Known gaps

- `install.sh` and `install.ps1` download artifacts without checksum
  verification.
- `.safe-anything-baseline.json` (24 accepted known-vulnerability findings) is
  gitignored and therefore unreviewable.
- External plugin authenticity is a tree hash, not a publisher signature.
- In-process plugins have no capability boundary.
- Action pinning is partial.
- Three different unsafe/suppression baselines disagree; the integrity baseline
  is stale.

## Related documentation

- [`TOOL_EXECUTION.md`](TOOL_EXECUTION.md)
- [`PLUGIN_SYSTEM.md`](PLUGIN_SYSTEM.md)
- [`SURREALDB_ARCHITECTURE.md`](SURREALDB_ARCHITECTURE.md)
- [`../../SECURITY.md`](../security/SECURITY.md)
