# Governance

## Current structure

Phoenix is currently maintained by its repository owner (`itsPremkumar`).
There is no elected council, no voting structure and no company behind the
project. This document describes what exists today; it does not promise
future roles.

| Role | Who | Responsibility |
|---|---|---|
| Maintainer / owner | Repository owner | Final review and merge decisions, releases, security response, conduct enforcement |
| Contributor | Anyone | Issues, pull requests, documentation, reviews |
| Agent-assisted contributor | Anyone using AI tooling | Same responsibility as any contributor for the changes they submit |

## How decisions are made

1. Small changes: a pull request reviewed by a maintainer.
2. Larger changes (architecture, plugin contracts, storage schema): discuss in
   an issue first, then implement with tests and documentation.
3. Repository policy (`AGENTS.md`, CI gates, lint policy) changes need
   maintainer approval; the rules themselves explain what they protect.
4. Disagreements are resolved by evidence (tests, reproducible measurements,
   source references), not by volume.

## What is documented, not invented

- There is no `GOVERNANCE.md` hierarchy beyond the owner-maintainer model.
- There is no `CODEOWNERS` file; `crates/OWNERS.toml` records concern ownership
  of crates.
- There is no paid support or response-time guarantee.

## Changes to governance

If maintainers are added or a formal structure is adopted, this file will be
updated in the same pull request that establishes it, with the real names and
roles.

## Related documentation

- [`MAINTAINERS.md`](MAINTAINERS.md)
- [`CODE_OF_CONDUCT.md`](../CODE_OF_CONDUCT.md)
- [`../development/CONTRIBUTION_WORKFLOW.md`](../development/CONTRIBUTION_WORKFLOW.md)
