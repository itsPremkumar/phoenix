# How Phoenix relates to other agent frameworks

This page is positioning, not a benchmark. No performance measurement was run,
no ranking is claimed, and every statement about another project is its public
positioning as of 2026-12, which you should verify against that project's own
documentation.

## The short version

Most agent projects are **libraries or SDKs** you embed in an application, in
Python or TypeScript. Phoenix is a **Rust-first, self-hosted platform**: an
agent runtime plus a workspace (web UI, CLI/TUI, local API, durable memory,
plugin host) that you run as a service on your own machine.

## Common reference points

| Project | Public positioning (verify upstream) | How Phoenix differs |
|---|---|---|
| OpenHands | Software-development agent platform | Phoenix is a general workspace/runtime with a plugin host, not focused on one agent product; it is Rust |
| Goose | Local AI agent with extensible extensions, written in Rust | Both are Rust and local-first; Phoenix adds a plugin SDK/host, HTTP API, web UI and multi-agent runtime |
| Letta | Stateful agents with a memory layer | Phoenix has its own memory substrate on SurrealDB and an agent runtime around it |
| LangGraph | Low-level graph orchestration library | Phoenix is an application/platform with a runtime, not a graph library |
| CrewAI | Role-based multi-agent orchestration | Phoenix has several multi-agent mechanisms (delegation, subagents, swarm, superagent) at different maturity levels |
| AutoGen / Microsoft Agent Framework | Conversational multi-agent research and enterprise agent framework | Phoenix is a standalone self-hosted platform, not a framework SDK |
| Pydantic AI, OpenAI Agents SDK, Google ADK, Strands | Provider/typed agent SDKs | Phoenix is model-provider-agnostic and ships a huge catalog, but is not an SDK |
| Mastra, Vercel AI SDK | TypeScript agent/LLM tooling | Phoenix's backend is Rust; the TS part is its UI |
| Rust-native agent frameworks (e.g. rig, Chidori) | Rust libraries/frameworks for building agents | Phoenix is a full application with storage, UI and plugin host, and is much larger |

## Where Phoenix is genuinely distinctive

- Rust-first whole platform, not a Python library.
- Self-hosted workspace with a web UI, CLI, TUI, HTTP API and supervised service.
- External SurrealDB as the only durable store, with a real migration ledger.
- Plugin-first host/SDK architecture.
- A large model catalog with a single configuration authority.

## Where Phoenix is behind

- Not production-ready: seven release gates are open.
- No documentation website, no published API specification (no OpenAPI), and
  until this change, no whole-system architecture documentation.
- Plugin reachability is incomplete (36 reachable of 86 definitions).
- Test registration has gaps (~185 files never compiled).
- No external adoption or ecosystem evidence is claimed.

## How to evaluate for yourself

1. Read [`FEATURE_MATRIX.md`](FEATURE_MATRIX.md) for what is actually implemented.
2. Build it (`docs/development/DEVELOPER_GUIDE.md`) and run it.
3. Compare on your requirements: language, self-hosting, memory, plugins,
   interfaces, licensing.
