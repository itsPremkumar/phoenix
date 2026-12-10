# Repository hygiene — what must never be shared

Phoenix keeps all operator secrets and live workspace data **outside** version control. The files below are ignored on purpose; verify they stay that way before sharing the repository or a release bundle.

## Never commit or attach

| Path | Why |
|---|---|
| `.env` | Live env secrets (e.g. `OPENROUTER_API_KEY` and other provider keys). Rotate at the provider if exposed. |
| `store.pass` (default `%APPDATA%\phoenix`) | SurrealDB root password. |
| `phoenix-link.key` (under the auth store: `$PHOENIX_HOME` or `%APPDATA%\phoenix`) | Phoenix Link private key. |
| `phoenix.surrealdb/` | Local datastore directory (legacy/sidecar data; size varies). Contains seeded and runtime records. |
| `backups/` | Timestamped `.surql` exports of that datastore — equally sensitive. |
| `phoenix.toml`, `llm.yaml` | Live operator config (only tracked `*.example` templates are committed). |
| `keys.toml`, `*.secrets.*`, `*.crt` | Key/secret material and certificates. |
| `.phoenix/`, `*.surrealdb/`, `.endpoints.env` | Local runtime state and generated endpoint config. |
| `*.db`, `*.sqlite*`, `*.pem`, `*.key`, `*.p12`, `*.pfx` | Local databases and key material. |

Configuration references these with `file:` / `env:` indirection. `${VAR}` placeholders inside `file:` paths are expanded at runtime, so paths stay portable across machines.

## Back up the datastore

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File .\powershell\runtime\backup-db.ps1
```

This resolves the SurrealDB CLI and password-file defaults like `seed/import.ps1` does (but passes the password via the `SURREAL_PASS` env var, never argv), then writes `backups/phoenix-<timestamp>.surql`. Override with `-Cli`, `-PassFile`, `-Endpoint`, `-Namespace`, `-Database`, `-User`, or `-OutputDir` if needed. The output directory is gitignored.

## Before sharing the repository

```powershell
# 1. Nothing sensitive is tracked
git ls-files | Select-String -Pattern '\.env$|store\.pass|\.key$|phoenix\.surrealdb|backups/'

# 2. Sensitive paths are still ignored
git check-ignore -v .env phoenix.surrealdb/ backups/

# 3. Working tree contains no unexpected files
git status --short --untracked-files=all
```

All three checks should come back empty / ignored as expected. If any secret or database dump was ever committed, treat it as compromised: rotate the credential and purge it from history, not just from the latest commit.
