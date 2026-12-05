# Phoenix repository instructions

## Database: no embedded engine

Phoenix uses a **single external SurrealDB server** as its only durable store.
Do not embed a database engine in this project.

- The durable store is the SurrealDB service reachable over `ws://` (normally
  `127.0.0.1:8000`), configured through `PHOENIX_SURREAL_ENDPOINT` /
  `[database.surreal]`. Production, tests, and local development all talk to
  that service; they never open an in-process database.
- Do **not** enable or add SurrealDB embedded-storage features: `kv-mem`,
  `kv-surrealkv`, `embedded-db`, or any equivalent in `Cargo.toml`,
  `[dev-dependencies]`, feature flags, or code. Do not add `mem://` or
  local-file datastore endpoints to make tests or runtime paths "work".
- No SurrealDB embedded-storage feature (`kv-mem`, `kv-surrealkv`,
  `embedded-db`) exists in any manifest today — do not add one in `Cargo.toml`,
  `[dev-dependencies]`, feature flags, or code, and do not reintroduce it to
  fix failing tests.
- Tests that need a store must use an isolated namespace/database on a real
  SurrealDB service, or be written as pure-logic tests with no datastore at all.
  Never enable an embedded engine just to make a test pass.
- Compiling the SurrealDB **Rust client SDK** into the binary is expected and
  unavoidable (all storage calls go through it). That is not an embedded
  engine; the rule above is about the storage engine, not the client library.

If a task appears to require an embedded database, stop and report the
conflict instead of adding the dependency.

## Evidence and verification

- Do not claim success from source reading alone: run the relevant gate
  (`cargo check`/`cargo test`, frontend `tsc`/unit tests, runtime probes) and
  report the exact command and result.
- Never weaken or delete tests or gates to make them pass. If a test premise is
  stale, update it to the canonical behavior and say so explicitly.
- Do not commit secrets or live operator configuration. `phoenix.toml`, `.env`,
  and `operator.toml` are read-only to tooling; propose patches instead.
