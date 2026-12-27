# FAQ

### What is Phoenix?

Phoenix is an open-source, self-hosted AI agent platform written in Rust. It runs long-lived agents with durable memory (external SurrealDB), tools, persona bots and proactive workers, served through a local HTTP API, web UI, CLI and TUI.

### Is Phoenix free and open source?

Yes. It is MIT licensed ([`../LICENSE`](../LICENSE)). You only pay your model provider for API usage.

### Who develops Phoenix?

It is an open-source project maintained by its repository owner (`itsPremkumar`). See [`community/MAINTAINERS.md`](community/MAINTAINERS.md).

### Is Phoenix built in Rust?

Yes: a Rust workspace of 167 Phoenix crates (plus 2 vendored crates) with a React/TypeScript web UI.

### What database does Phoenix use?

An external SurrealDB server is the only durable store. The pinned version and default endpoint are defined in [`../config/versions.json`](../config/versions.json) and [`../config/endpoints.json`](../config/endpoints.json). Phoenix never embeds a database engine in-process.

### Does Phoenix support multiple agents?

Yes, at several levels: subagent delegation (`delegate`/`transfer`/`spawn`), a subagent runtime, swarms, fleets, a workforce, group chat and a superagent orchestrator. Maturity varies; see [`FEATURE_MATRIX.md`](FEATURE_MATRIX.md).

### Does Phoenix support MCP?

Yes: it is an MCP client over stdio JSON-RPC, with MCP task support. Configure servers under `[[tools.mcp_servers]]` in `phoenix.toml`.

### How many models and providers are supported?

The shipped catalog currently contains 9,049 model entries (9,023 enabled) from 260 providers. The shipped `chat` alias resolves to `openai/gpt-4o-mini` and uses `OPENAI_API_KEY`. The `default_provider` in the operator template is only a fallback for unqualified model ids. The catalog files `config/models.toml` and `config/providers.toml` are the authorities.

### What is "plugin-first"?

Every backend feature is implemented as a plugin crate behind the plugin host and SDK, and the host only composes/activates/supervises them. The ecosystem is uneven: 86 plugin definitions exist, 36 are reachable, and some plugin types are exported but never mounted.

### Is Phoenix production-ready?

No. It is under active development. [`STATUS.md`](STATUS.md) reports `production_ready: false` with seven unverified release gates.

### Which operating systems are supported?

Windows is the primary setup path (`setup.ps1`); Linux and macOS use `setup.sh`; Git Bash works on Windows.

### Does Phoenix work without internet?

The runtime, UI and database are local, but agent turns call your chosen model provider, so internet plus a provider key is required for model responses.

### How do I install Phoenix?

Clone the repository and run `./powershell/entrypoints/setup.ps1` (Windows) or `bash setup.sh` (Linux/macOS), then add your provider key to `.env` and your default model to `operator.toml`. See [`GETTING_STARTED.md`](GETTING_STARTED.md).

### How can I contribute?

See [`../CONTRIBUTING.md`](plans/CONTRIBUTING.md) and [`development/CONTRIBUTION_WORKFLOW.md`](development/CONTRIBUTION_WORKFLOW.md). Security issues go through [`../SECURITY.md`](security/SECURITY.md).

### What can agents do without me prompting?

Background loops (scheduler, proactive engine, superagent, goal autopilot) run in the always-on service. Consequential proactive actions are approval-gated, so nothing is supposed to happen without your approval within the configured permissions.

### Something is broken. Where do I look?

[`user/TROUBLESHOOTING.md`](user/TROUBLESHOOTING.md), then `phoenix doctor`, `phoenix service logs`, and [`STATUS.md`](STATUS.md).
