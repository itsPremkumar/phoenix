# Use cases

These are realistic uses of what Phoenix actually implements today, with the
limits you should expect. They are not customer stories; no adoption is claimed.

## 1. Self-hosted AI workspace

Run one always-on service on your machine with chat, projects, kanban,
messaging, bots and a web UI, backed by your own SurrealDB.

- Needs: Windows/Linux/macOS, provider key, ~4 GB+ RAM for the build.
- Limits: not production-ready; UI verification is partial.

## 2. Coding and repository work

Use the agent with filesystem, shell, apply-patch, browser and web tools to read,
edit and verify a codebase, from the CLI (`phoenix exec`) or the API.

- Needs: a model with strong tool calling; sandbox or approval posture chosen
  deliberately.
- Limits: approval-gated tools park the run until you approve; sandboxing is
  optional and platform-specific.

## 3. Research with durable memory

Ask long-running questions and keep results in agent memory across sessions;
hybrid recall (lexical + vector + graph) brings relevant context back.

- Needs: a configured embedding provider for semantic recall (the default
  embedder is token hashing).
- Limits: memory consolidation and retrieval are implemented but some memory
  tests are not wired into CI.

## 4. Multi-agent coordination

Delegate work to subagents, run swarms, use the superagent for assignment
queues, or let the goal autopilot decompose a goal.

- Needs: model capacity and budget; understand which mechanisms are mature
  (`FEATURE_MATRIX.md`).
- Limits: fleet/workforce councils are experimental; superagent delegation
  degrades to self-run in the default composition.

## 5. Proactive briefings

Let watch rules and the proactive engine prepare briefs and cards while you are
away, with actions gated on your approval.

- Needs: scheduler and service running; configured watches.
- Limits: some trigger families are declared but not sourced; the suggestion
  inbox is in-memory.

## 6. Plugin and tool development

Extend the platform with a Rust plugin crate against `phoenix-plugin-sdk`, or
add MCP servers through configuration.

- Needs: Rust toolchain; see `docs/development/PLUGIN_DEVELOPMENT.md`.
- Limits: no hot reload; only four permission kinds are enforced; there is no
  sandbox for in-process plugins.

## 7. Document and media processing

Parse and generate documents (13 input, 4 output formats), transcribe or
synthesize speech, analyze images and OCR.

- Needs: the relevant tool bundle enabled in composition.
- Limits: voice/multimodal quality depends on configured providers.

## 8. Team / company workspace experiments

Explore the company-OS surfaces: departments, apex executive loops, workforce
rosters and war rooms.

- Limits: many company/workforce surfaces are early; treat as experimental.

## Anti-use-cases

- **Production-critical deployment**: not yet; seven release gates are open.
- **Hostile multi-tenant hosting**: the app connects to SurrealDB as root and
  relies on application-level owner scoping.
- **Untrusted plugin execution**: in-process plugins are trusted code.
