# Maintainers

## Current maintainers

| Name | GitHub | Role |
|---|---|---|
| Prem Kumar | `itsPremkumar` | Repository owner, maintainer |

This list reflects the actual repository ownership today. It is not a list of
aspirational roles.

## Responsibilities

Maintainers:

- Review and merge pull requests.
- Keep CI gates meaningful (no weakening without approved evidence).
- Regenerate `docs/STATUS.md`; never hand-edit it.
- Triage issues and security reports (see [`SECURITY.md`](../security/SECURITY.md)).
- Cut releases following [`RELEASE_PROCESS.md`](../development/RELEASE_PROCESS.md).
- Enforce the [`CODE_OF_CONDUCT.md`](../CODE_OF_CONDUCT.md).

## Concern ownership

`crates/OWNERS.toml` records per-crate concern owners, roles
(`contract`, `engine`, `surface`, `bundle`, `toolkit`, `root`, `zone`) and
statuses (`live`, `parked`, `planned`, `wired-pending`). It is not a GitHub
`CODEOWNERS` file and does not assign review automatically.

## Becoming a maintainer

There is no formal process yet. Sustained, high-quality contributions and
constructive review are the realistic path; any change in maintainer list will
be recorded here and in [`GOVERNANCE.md`](GOVERNANCE.md).
