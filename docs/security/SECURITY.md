# Security Policy

## Reporting a vulnerability

Do **not** open a public issue for a security vulnerability. Use GitHub's
private vulnerability reporting for this repository
(**Security → Report a vulnerability** on `itsPremkumar/phoenix`), or contact
the repository owner directly and allow time for a fix before any public
disclosure.

Include: the affected component (crate, script, route or workflow), a minimal
reproduction, and your assessment of impact. You will get an acknowledgement,
a fix timeline and credit if you want it.

## Scope

- Rust workspace crates (`crates/**`) and their HTTP/tool/plugin surfaces.
- The gateway, service supervision and store (SurrealDB) configuration.
- Installers and packaging scripts (`powershell/entrypoints/setup.ps1`, `setup.sh`, `scripts/*`).
- CI workflows (`.github/workflows/**`) — supply chain is in scope.

## Non-scope

- The operator's own machine beyond the files Phoenix writes.
- Third-party model providers' availability or content.

## Ground rules baked into the repo

- SurrealDB is the only durable store; nothing else persists operator data.
- Secrets live in gitignored `.env` / OS credential stores. `.env.example` is
  the only tracked env template and contains blank application-level names.
  Provider credential names stay in `config/providers.toml` and are not copied
  into the template. `config/secrets.example.env` is a pointer with no
  assignments. CI checks the boundary through
  `scripts/model-config/check-model-config.mjs` (invariant I5).
- Dependencies are scanned for advisories (`cargo deny check` with an empty
  ignore list in `deny.toml`, plus a `cargo audit` job in CI); CI fails on new
  high/critical findings. `zip` is pinned to the fixed major (≥ 9).
- Most third-party actions are pinned to full commit SHAs (e.g. `oven-sh/setup-bun`, `taiki-e/install-action`); the first-party `actions/checkout@v4`, `actions/setup-node@v4`, and `actions/upload-artifact@v4` steps are still tag-pinned — treat SHA pinning as partial until those are pinned too (see the `uses:` lines in `.github/workflows/*.yml`).
- Local endpoints default to `127.0.0.1` only (`config/endpoints.json`);
  non-loopback SurrealDB endpoints require `wss://` with credentials.

## Supported versions

Only the `main` branch receives security fixes. Tags, when cut, are supported
until the next tag supersedes them.
