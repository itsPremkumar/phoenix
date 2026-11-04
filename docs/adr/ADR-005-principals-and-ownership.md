# ADR-005: Real principals and per-resource ownership before any non-loopback deployment

- Status: accepted
- Date: 2026-10-19
- Scope: `crates/compat/security/phoenix-identity`, `crates/hosts/phoenix-api`, `crates/phoenix-storage`

## Context

Phoenix's first authentication story was a static bearer token: if `server.api_token` was
configured, every `/api/*` route required `Authorization: Bearer <token>`. There was no
principal behind the token, no owner for any resource, and therefore no per-resource
authorization. The listener had to stay bound to loopback.

Alpha's answer is a real identity stack: local password auth, OIDC, personal access tokens,
session cookies, a config-compiled RBAC provider that fails closed, and three isolation axes
(user, project, thread).

## Decision

Phoenix implements principals and ownership **before** the service is exposed to a network.

- `crates/compat/security/phoenix-identity` owns principals, roles, resources, actions and permissions. It has
  no knowledge of HTTP, SQL or storage.
- The role policy is compiled from configuration and **fails closed**: an unknown role,
  resource or action is a configuration error, not a silent allow. A principal with no roles
  holds no permission.
- Passwords are hashed with Argon2id. Session and personal access tokens are stored only as
  keyed hashes, and the session signing key is generated on first use and persisted in the
  database.
- A credential that is presented but invalid is a hard failure. It never falls back to a
  weaker identity.
- Owned resources carry an `owner_id`. A resource belonging to another account answers `403`;
  a resource that does not exist is left to the handler, which answers `404` for a
  well-formed identifier and `400` for a malformed one.
- The configured static `server.api_token` becomes a **service principal**: a machine identity
  that is not a user, owns nothing, and exists so a single-operator deployment keeps working.

## Consequences

- Phoenix can express "this account may run that task" rather than "this process may run that
  task".
- The listener may eventually bind to a non-loopback address, but only after a threat-reviewed
  deployment profile, a backup and restore story, and per-route authorization coverage exist.
  That is still open work, tracked in the port plan's Phase 1.
- A personal access token may only *narrow* its owner's permissions, never widen them.
- The browser workspace needs a login surface before it can talk to an authenticated API;
  that belongs to the frontend phase.
