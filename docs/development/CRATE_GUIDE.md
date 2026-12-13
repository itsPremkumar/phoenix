# Crate guide

## Layers

| Layer | Path | Count | Put here when… |
|---|---|---|---|
| Kernel | `crates/kernel` | 7 | It is domain vocabulary, configuration, or plugin-host infrastructure |
| Contracts | `crates/contracts` | 10 | It is a pure shared type with no I/O |
| Platform | `crates/platform` | 39 | It is infrastructure: storage, durable execution, security, runtime, observability |
| Plugins | `crates/plugins` | 88 | It is a feature capability built on the plugin SDK |
| Hosts | `crates/hosts` | 23 | It is a binary, entry point, or API route family |

Counts are crate manifests in the working tree: 167 Phoenix crates under
`crates/` plus 2 vendored Swiftide crates; 168 effective Cargo members.

## Naming

- `phoenix-<domain>` for libraries (`phoenix-agent`, `phoenix-memory`).
- `phoenix-api-<family>` for HTTP route families.
- `phoenix-storage-<domain>` for storage pieces.
- `phoenix-tui-<part>` for terminal UI pieces.
- Plugin crate directory names must match their package names.

## Dependency rules

- Hosts may depend on plugins and platform; plugins may depend on platform and
  contracts; kernel is foundational.
- Do not create cycles. The architecture tests (`phoenix-arch-tests`) enforce
  boundaries and composition budgets.
- Prefer `[workspace.dependencies]` over ad-hoc path/version declarations.
- Two known exceptions exist today: three plugin crates depend on the
  `phoenix-web` host library, and 38 plugin edges go straight to
  `phoenix-storage-surrealdb` instead of the facade. Do not add more without a
  review.

## Adding a crate

1. Create `crates/<layer>/<name>` with `Cargo.toml`, `src/lib.rs`, tests.
2. Add it to the root `Cargo.toml` `members` (and `[workspace.dependencies]` if
   others will use it).
3. Set `edition.workspace = true`, `license.workspace = true`, etc.
4. Add `[lints] workspace = true`.
5. Add a row to `crates/OWNERS.toml` if it is a top-level concern.
6. Document its purpose in the crate-level docs.
7. Run `cargo check -p <name> -j 1` and the workspace gates.

## Removing a crate

Follow the delete-gate process: evidence packet via
`powershell/qa/gates/qa-delete-gate.ps1`, and a row in
`docs/PLUGIN_MIGRATIONS.md` if any plugin surface (id, route, tool, service key,
health endpoint) disappears.

## Known workspace anomalies

- `phoenix-workflow` is excluded and orphaned (nothing depends on it).
- `phoenix-python` is an empty manifest+lib.
- `phoenix-agent-terminal-ui` (107k lines) is not consumed by any host.
- `phoenix-context-management` is unwired and duplicated by in-agent compaction.
- Seven `phoenix-durable-*` crates are members only through path deps.
- Two phantom `OWNERS.toml` rows (`phoenix-subagent-control`, `phoenix-spill`)
  point at nonexistent paths.
- Edition and MSRV drift: 19 crates use edition 2024; three require Rust 1.90
  while the workspace floor is 1.87.

These are recorded for visibility; fixing them requires separate approval.
