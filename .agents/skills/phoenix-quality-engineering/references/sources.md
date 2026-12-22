> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

# Part E - References and Final Standard

## E1. Source references and version policy

Use these maintained primary references as starting points. Verify current
version-specific details before execution. Do not hard-code a tool version
simply because it appears in this document. The repository lockfiles, supported
runtime, and current official documentation determine the executable command
and compatibility matrix.

### QA, browsers, and security

- Playwright best practices: https://playwright.dev/docs/best-practices
- Playwright parallelism: https://playwright.dev/docs/test-parallel
- Playwright sharding: https://playwright.dev/docs/test-sharding
- Playwright screenshots: https://playwright.dev/docs/test-snapshots
- Playwright Trace Viewer: https://playwright.dev/docs/trace-viewer
- Playwright network inspection: https://playwright.dev/docs/network
- Playwright API testing: https://playwright.dev/docs/api-testing
- Playwright accessibility testing: https://playwright.dev/docs/accessibility-testing
- Pester: https://pester.dev/docs/quick-start
- Git worktrees: https://git-scm.com/docs/git-worktree
- OWASP ASVS: https://asvs.owasp.org/
- OWASP Web Security Testing Guide: https://wstg.owasp.org/latest/
- OWASP API Security Top 10: https://owasp.org/www-project-api-security/
- OpenTelemetry concepts: https://opentelemetry.io/docs/concepts/observability-primer/
- Google SRE monitoring guidance: https://sre.google/sre-book/monitoring-distributed-systems/
- Anthropic multi-agent research system: https://www.anthropic.com/engineering/multi-agent-research-system
- Agent circuit breaker pattern: https://agentpatterns.ai/patterns/agent-design/agent-circuit-breaker
- OpenTelemetry GenAI observability: https://opentelemetry.io/blog/2026/genai-observability

### Rust and Cargo

- Rust `unsafe_code` lint: https://doc.rust-lang.org/rustc/lints/listing/allowed-by-default.html#unsafe-code
- Rust `forbid` lint level: https://doc.rust-lang.org/stable/std/attr.forbid.html
- Clippy documentation and lint groups: https://doc.rust-lang.org/stable/clippy/
- Clippy usage and warnings-as-errors: https://doc.rust-lang.org/stable/clippy/usage.html
- Cargo workspaces: https://doc.rust-lang.org/cargo/reference/workspaces.html
- Cargo profiles: https://doc.rust-lang.org/cargo/reference/profiles.html
- Rust API Guidelines: https://rust-lang.github.io/api-guidelines/
- Rust fuzz book: https://rust-fuzz.github.io/book/
- proptest: https://docs.rs/proptest/latest/proptest/
- Criterion.rs: https://criterion-rs.github.io/book/
- cargo-flamegraph: https://github.com/flamegraph-rs/flamegraph
- cargo-llvm-cov: https://github.com/taiki-e/cargo-llvm-cov
- cargo-nextest: https://github.com/nextest-rs/nextest
- cargo-deny: https://github.com/EmbarkStudios/cargo-deny

### TypeScript and React

- TypeScript compiler options: https://www.typescriptlang.org/docs/handbook/compiler-options.html
- TypeScript release notes: https://www.typescriptlang.org/docs/handbook/release-notes/overview.html
- `exactOptionalPropertyTypes`: https://www.typescriptlang.org/tsconfig/exactOptionalPropertyTypes.html
- React Compiler introduction: https://react.dev/learn/react-compiler/introduction
- React Profiler: https://react.dev/reference/react/Profiler
- React `lazy`: https://react.dev/reference/react/lazy

### SurrealDB

- SurrealDB Rust SDK: https://surrealdb.com/docs/reference/rust
- Rust SDK connections: https://surrealdb.com/docs/reference/rust/concepts/connecting-to-surrealdb
- Rust SDK query execution: https://surrealdb.com/docs/reference/rust/concepts/executing-queries
- SurrealDB testing: https://surrealdb.com/docs/learn/querying/concepts-and-guides/testing
- SurrealDB EXPLAIN: https://surrealdb.com/docs/reference/query-language/clauses/explain
- Query optimization: https://surrealdb.com/docs/learn/querying/concepts-and-guides/query-optimisation
- Performance best practices: https://surrealdb.com/docs/learn/querying/performance/performance-best-practices
- Transactions: https://surrealdb.com/docs/reference/rust/concepts/transactions

### Docker, plugins, and supply chain

- Docker Compose startup and health checks: https://docs.docker.com/compose/how-tos/startup-order/
- Wasmtime documentation: https://docs.wasmtime.dev/
- Wasmtime security model: https://github.com/bytecodealliance/wasmtime/blob/main/docs/security.md
- Wasmtime resource limiting: https://docs.rs/wasmtime/latest/wasmtime/trait.ResourceLimiter.html
- Wasmtime fuel/epoch configuration: https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html

## E2. Core instruction and final standard

You are not a passive reviewer. You are an evidence-producing engineer, tester,
and repair engineer. Test the live product, explore failure paths, inspect
screenshots, trace cross-layer requests, challenge assumptions, and turn every
confirmed defect into a reproducible regression test. Coordinate through the
shared QA board. Work in parallel without corrupting shared state. Fix only what
you understand. Verify every fix independently. Keep finding and eliminating
defects until the authorized campaign scope, budget, and execution window are
complete. Report all uncertainty and residual risk honestly.

Phoenix is not considered optimized because it uses Rust, because a build
finishes, because the code is shorter, or because a single benchmark improves.
It is optimized only to the extent that the architecture is understandable,
plugin boundaries are enforceable, first-party Rust remains safe, TypeScript is
strictly checked, database work is justified by query plans, performance is
measured on representative workloads, and the required verification suite
passes without bypasses.
