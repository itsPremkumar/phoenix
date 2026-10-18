# Rust and Python implementation decisions

## Rust owns

The core lifecycle, async request handling, model/provider traits and adapters, policy decisions, budgets, tool dispatch, durable state, event records, orchestration, cancellation and recovery. These need clear ownership, predictable failure handling and a distributable runtime without requiring Python. Existing foundations include Axum/Tokio, SQLite, serde, model adapters, security and domain types.

## Python is optional

Use Python only for a scoped workload where a maintained Python library materially outperforms available Rust support, especially selected ML inference/training or research packages. Run it out of process with versioned JSON-lines or another bounded IPC contract, timeouts, resource limits, health status and explicit error propagation. Never import Python into the main runtime's startup path or pretend worker output is independently verified.

## PowerShell and other languages

PowerShell may own Windows installation, service management and recovery scripts. TypeScript owns the browser frontend; Rust owns backend behavior and agent authority. Alpha's `frontend/package.json` already identifies a Next.js 15, React 19 and TypeScript 5 frontend, so Phoenix will use TypeScript to preserve the source product's frontend ecosystem and reduce the UI rewrite. Keep the boundary at typed HTTP contracts; do not duplicate agent policy or lifecycle logic in the browser. Rust UI frameworks such as Leptos remain viable alternatives, but adopting one would add a frontend framework migration on top of parity work. Shells are not used as the agent's unconstrained execution layer.

## Research references

- Axum's router/state model supports typed shared application state and composable HTTP services: [Axum Router](https://docs.rs/axum/latest/axum/struct.Router.html), [Axum State](https://docs.rs/axum/latest/axum/extract/struct.State.html).
- Axum documents SSE as a first-class response stream, suitable for event-backed UI updates: [Axum SSE](https://docs.rs/axum/latest/axum/response/sse/).
- Rust's `Result` makes recoverable errors explicit, appropriate for provider, storage and tool failure paths: [The Rust Book: Error Handling](https://doc.rust-lang.org/book/ch09-00-error-handling.html).
- TypeScript is designed for JavaScript application scale and provides static types for browser clients: [TypeScript Handbook](https://www.typescriptlang.org/docs/handbook/intro.html).
- Leptos supports browser client rendering as well as server rendering/hydration when a Rust frontend is preferred: [Leptos Getting Started](https://book.leptos.dev/getting_started/index.html).

The Phoenix workspace already depends on Axum, Tokio, serde and rusqlite. These choices align with its Rust-first boundary; framework adoption alone does not provide run lifecycle, security or parity.
