# OpenClaw 2.0 feature analysis and Phoenix parity plan

**Reference:** `openclaw/openclaw` at tag `v2026.8.1` (the "OpenClaw 2.0" release), cloned
shallow into a scratch directory for this analysis.

```bash
git clone --depth 1 --branch v2026.8.1 --single-branch https://github.com/openclaw/openclaw.git
```

The reference is a TypeScript/pnpm monorepo (`src/`, `ui/`, `crates/`, `packages/`) with a
Rust component (`crates/agent-core`, `crates/plugin-sdk`, `crates/memory-host-sdk`, …). Phoenix
is a Rust workspace, so the port is a *behavioural* port, not a line-by-line translation: the
contracts below are re-expressed with Phoenix's existing crate boundaries, SQLite-only storage
rule, event spine and fail-closed policy style.

---

## 1. What OpenClaw 2.0 actually changed

The release notes (`docs/releases/2026.8.1.md`) group the work into fifteen areas. The ones
that carry a *runtime* contract — as opposed to packaging, native apps, or UI polish — are:

| Area | Reference | Core contract |
|---|---|---|
| Automations & scheduling | `src/cron/**` | Persisted scheduler: `at` / `every` / `cron` / `on-exit` / `stream` schedules, four payload kinds, per-job tool policy, delivery modes, run history, backoff, auto-disable. |
| Memory | `crates/memory-host-sdk`, `docs/plugins/memory-*.md` | Search, inspect, import, remove; cross-conversation recall scoped to an eligible agent. |
| Skills | `docs/automation/*`, `skills/` | Create → validate → find → install → call as one connected path; a workshop holding proposals, checks and applied history. |
| Plugins & integrations | `src/plugins/**`, `docs/plugins/**` | Browse, search, install, enable, disable, remove from one surface; manifest contract; permission requests. |
| Onboarding | `docs/start/onboarding*.md` | Detect AI access that already exists on the machine, verify it with a *live* completion, and only then persist it. |
| Security & privacy | `docs/gateway/security/**` | Approvals stay bound to the exact request/command/session/person; protected credentials reach destinations without entering model-visible text. |
| Models & providers | `crates/model-catalog-core` | One catalog; provider and authorized-account order preserved. |
| Sessions | `docs/releases/2026.8.1/installation-and-onboarding` | Conversations, history and context on SQLite so they survive restarts. |
| Browser & computer use | `docs/gateway/*` | Signed-in browser sessions through an isolated managed profile. |
| Messaging | `docs/channels/**` | 20+ channel plugins behind one gateway. |
| Updates & maintenance | `docs/install/**` | Inspect the installation before replacing it; verified backups; rollback. |
| Quality of life | — | Past conversations, visible progress on long jobs, doctor recovery. |

---

## 2. Gap analysis against Phoenix

| OpenClaw 2.0 capability | Phoenix before this branch | Gap |
|---|---|---|
| **Automations scheduler** (`src/cron`) | No scheduler at all. `phoenix-orchestrator` schedules *goal tasks* (DAG work), and `phoenix-evolution` has a job scheduler, but nothing schedules a *prompt* or a *command* on a wall-clock or cron cadence. | **Large — the flagship gap.** |
| **Onboarding with credential detection** | `phoenix.toml.example` is hand-edited. `phoenix doctor` validates but never discovers. | **Medium.** |
| **Plugin lifecycle management** | `crates/kernel/phoenix-plugins` is a *linked* kernel: manifests, dependencies, grants, rollback. There is no registry, no install/remove, no persisted enable/disable. | **Medium.** |
| **Memory import / export** | `GET/POST /api/memory`, `DELETE /api/memory/{id}`, search, proposals. No import from an external file, no export. | **Small.** |
| **Cron timezone support** | n/a | Phoenix ships no tz database; UTC-only cron is an accepted, documented limitation. |
| Channel gateway, native apps, canvas, voice, computer use, cloud multiplayer | Not present | **Out of scope** — these need a hosted/mobile surface Phoenix does not have. |
| Sessions on SQLite | Already done (`threads`, `messages`, `runs` on SQLite) | Closed. |
| Approvals bound to the exact call | Already done (`call_bound_approvals.sql`, session grants) | Closed. |
| Model catalog / provider order | Already done (`crates/plugins/models/phoenix-models` registry + router) | Closed. |
| Skills create → validate → call | Already done (`crates/plugins/tools/phoenix-skills`, `skill_manage`) | Closed. |
| Self-evolution with measured promotion | Already done, and ahead of upstream | Closed. |

**Conclusion.** The single most important OpenClaw 2.0 capability Phoenix does not have is the
**Automations scheduler** — the subsystem the release calls out as "Scheduled work comes
together under one name across the agent, Control UI, command line, docs, and supported native
apps". The next most important are **guided onboarding** (2.0's headline: "2.0 detects an
existing ChatGPT or Claude subscription, your API keys, or a local model and wires it up for
you. No config files to hand-edit") and the **plugin lifecycle** (2.0: "Admins can browse,
search, install, enable, disable, and remove plugins from the Control UI").

---

## 3. What this branch implements

### 3.1 `crates/compat/scheduling/phoenix-automations` — the Automations subsystem (new crate)

Ported contracts, in Phoenix's idiom:

* **Schedule kinds** — `At` (one-shot), `Every` (fixed interval with an anchor), `Cron`
  (5- or 6-field expression). The reference's `on-exit` and `stream` kinds are *event-driven*
  and depend on a supervised process tree; they are deliberately **not** ported and the omission
  is recorded in the crate docs.
* **Cron parser** (`cron.rs`) — a self-contained parser: `*`, `,`, `-`, `/`, month and day names,
  Vixie `OR` semantics when both day-of-month and day-of-week are restricted, and croner-style
  `+` modifier on day-of-week for `AND` semantics. Bounded forward search, no unbounded scan.
* **Payload kinds** — `system_event` (enqueue a system message, no model call), `agent_message`
  (a model-backed turn), `command` (an explicit argv executed on the host, no model call).
  The reference's `script` payload depends on OpenClaw's JavaScript code-mode executor and is
  not portable; it is omitted.
* **Session targets** — `main` (enqueue into a bound thread), `isolated` (a dedicated thread per
  job), `custom` (a named thread that persists across runs).
* **Tool policy** — a stored allowlist per job; a job may only use the tools it was created
  with and can never widen them. Mirrors the reference's `toolsAllow`.
* **Delivery** — `none`, `log` (a recorded, inspectable result), and `webhook` (an HTTP POST
  guarded by Phoenix's existing SSRF policy). Chat-channel announce delivery is not portable
  without the channel gateway and is omitted.
* **Failure policy** — consecutive-failure counting, a bounded backoff, **auto-disable after 10
  consecutive run failures** (the reference's exact threshold) with the reason persisted, and a
  separate schedule-error counter that auto-disables after 3 schedule errors. A successful run
  resets both.
* **One-shot semantics** — an `At` job deletes itself after a successful run unless
  `keep_after_run` is set; a failed one-shot stays, disabled, for inspection.
* **Run history** — every run is a row with its status, duration, bounded output, and error.
* **Restart recovery** — a job whose run was interrupted by a previous process is reconciled at
  startup, exactly like `phoenix`'s existing run recovery.

### 3.2 Storage

`migrations/0027_automations.sql` adds `automations` and `automation_runs`; the job row keeps
its schedule and payload as JSON so the schema does not have to change when a payload kind
gains a field, and keeps the frequently-queried columns (`enabled`, `next_run_at`,
`owner_id`) as real columns so the due-job query stays an index scan.

### 3.3 API

`GET/POST /api/automations`, `GET/PATCH/DELETE /api/automations/{id}`,
`GET /api/automations/{id}/runs`, `POST /api/automations/{id}/run` (force),
`POST /api/automations/{id}/enable`, `POST /api/automations/{id}/disable`.
Owner-scoped like every other Phoenix resource.

### 3.4 CLI

`phoenix automations` (with `phoenix cron` as an alias):
`list`, `add`, `show`, `enable`, `disable`, `remove`, `run`, `runs`.

### 3.5 Agent tool

`automation_manage` — the model can list, create, enable, disable and remove automations, so
the agent can promote a repeated request into a schedule the way OpenClaw's `automations` tool
does. The tool is bounded: it may only manage automations it owns, and it can never widen a
job's tool policy.

### 3.6 Onboarding — `phoenix onboard`

Ported from the reference's onboarding contract:

1. **Discover** AI access that already exists on the machine: `OPENAI_API_KEY`,
   `ANTHROPIC_API_KEY`, `OPENROUTER_API_KEY`, `GEMINI_API_KEY`, `DEEPSEEK_API_KEY`,
   `XAI_API_KEY`, `GROQ_API_KEY` and `MISTRAL_API_KEY`.
2. **Discover** a reachable local model server (Ollama on `127.0.0.1:11434`, LM Studio on
   `127.0.0.1:1234`) and list the models it already has loaded. Nothing is downloaded.
3. **Verify** the chosen candidate with a *real* completion. A candidate that cannot answer is
   never persisted. The probe asks for sixteen tokens, so it stays cheap.
4. **Write** a `phoenix.toml` with the provider, the model, a loopback listener and a safe
   default tool profile (a read-only workspace, no shell).

`phoenix doctor` reports the same detection, so an existing installation can be checked without
hand-editing. Doctor stays read-only by design — the repair path is `phoenix onboard --force`,
which writes a *new* configuration rather than patching the existing one.

### 3.7 Plugin lifecycle — `phoenix plugins`

`phoenix plugins list` grows into a registry surface: `packages`, `search`, `install`, `enable`,
`disable`, `remove`. A *registry* is a directory of plugin packages, each with a
`phoenix-plugin.json` manifest that is validated against the same rules the linked kernel
already enforces (id shape, API version, dependency list, permission requests). Installing
copies a package into the registry directory and records its activation state; enabling and
disabling are persisted and are honoured at startup by the plugin host.

A package is a **declarative** plugin: it carries a manifest and no native code, so installing
one cannot execute anything. Its tools are bounded HTTP requests that pass the egress guard on
every call, and a package starts disabled — enabling it grants exactly the permissions it
declared and nothing more. This is the "browse, search, install, enable, disable, remove"
surface from the 2.0 release notes, restricted to operator-authored packages on the local disk:
no code is downloaded or executed from a network registry. See
[`PLUGIN_REGISTRY.md`](PLUGIN_REGISTRY.md).

### 3.8 Memory import / export

`phoenix memory export [--scope S] [--file PATH]` writes the workspace memories as JSON
lines; `phoenix memory import FILE` (or `-` for standard input) reads them back. The import
uses the same bounds as a memory written through the API, and a line that cannot be read is
reported rather than silently skipped. The HTTP surface already had
`GET /api/memory/export` and `POST /api/memory/import`; the CLI closes the gap the reference's
"search, inspect, import, and remove memory" contract describes.

---

## 4. Deliberate omissions

| Reference feature | Why it is not ported |
|---|---|
| `on-exit` and `stream` schedules | Both need a supervised, long-lived process tree under the gateway. Phoenix's execution model is per-turn spawn-and-kill, so an event-driven watcher has no honest equivalent. |
| `script` payloads and condition-trigger scripts | They run OpenClaw's JavaScript code-mode executor. Porting it would mean embedding a script runtime in Phoenix, which is a larger change than a parity task should make. |
| Chat-channel delivery (`announce`) | Needs the channel gateway (Telegram/Slack/Discord/…). Phoenix has no channel plugins; `webhook` and `log` delivery cover the same ground. |
| Timezone-aware cron | Phoenix ships no IANA tz database. Cron is evaluated in UTC and the CLI says so. |
| Models/providers/plugins as installable packages | The reference unbundled providers into npm packages. Phoenix's providers are compiled in; a package manager for them is a distribution change, not a feature. |
| Native apps, canvas, voice, computer use, cloud multiplayer | Mobile/desktop/hosted surfaces Phoenix does not have. |

---

## 5. Evidence

### 5.1 Automated

* `crates/compat/scheduling/phoenix-automations/src/cron.rs` — parser and next-occurrence tests, including the
  Vixie `OR` case and the `+` modifier.
* `crates/compat/scheduling/phoenix-automations/src/service.rs` — lifecycle, backoff and auto-disable tests.
* `crates/phoenix-storage/src/automations.rs` — persistence round-trip and due-claim tests.
* `crates/hosts/phoenix-api/tests/automations.rs` — HTTP contract tests.
* `crates/hosts/phoenix-cli/src/onboard.rs` — detection and verification tests.
* `crates/kernel/phoenix-plugins/src/registry.rs` — manifest validation and lifecycle tests.

`cargo test --workspace` passes with no failures.

### 5.2 End-to-end, on this machine

The new surfaces were exercised against a real installation:

```
$ phoenix automations add --name "Morning brief" --cron "0 7 * * *" --message "Summarize the night"
Created automation auto_01a15858-c2ca-7063-9761-31f47a6a1485 (Morning brief)
Next run: 2026-10-21T07:00:00+00:00

$ phoenix automations list
ID                                     SCHEDULE                     PAYLOAD        STATE        NAME
auto_01a15858-c2ca-7063-9761-31f47a6a1485 cron 0 7 * * * (UTC)         agent_message  enabled      Morning brief
```

```
$ phoenix plugins install examples/plugins/acme-status
Installed plugin package acme.status (version 1.0.0).
It is disabled. Enable it with `phoenix plugins enable acme.status`.

$ phoenix plugins enable acme.status
Plugin package acme.status is now enabled.
Granted permissions: tools.register

$ phoenix plugins list
acme.status                              active     tool.acme_status
phoenix.tools.filesystem                 active     workspace.filesystem.read, workspace.filesystem.write
```

The declarative package mounts as a real plugin, with exactly the permissions it declared and
nothing more.

```
$ phoenix onboard
Looking for AI access on this machine...

Found 1 option(s):
  1. openrouter — OPENROUTER_API_KEY is set (model openai/gpt-4o-mini)

Trying openrouter (openai/gpt-4o-mini model)...
  verified

Wrote `phoenix.toml` for provider `openrouter` and model `openai/gpt-4o-mini`.
```

The candidate was verified with a **real completion** against the configured provider, and the
configuration it wrote was then accepted by `phoenix doctor` and used by `phoenix exec` to reach
the same provider.

```
$ phoenix doctor
ok    automations.scheduler 2 of 2 automation(s) are scheduled
ok    plugins.registry     0 of 0 plugin package(s) are enabled
ok    models.credentials   1 provider credential(s) available
      - openrouter: OPENROUTER_API_KEY is set
```

## 6. The second batch: the remaining recommendations

The gap list above named more than the automations subsystem. The rest of the
recommendations are implemented in this branch as well, in the same order of
value:

| Recommendation | Where | What it is |
|---|---|---|
| **Provider capture** | `crates/plugins/models/phoenix-models/src/capture.rs`, `crates/platform/security/phoenix-security/src/capture.rs` | A redacted record of the exact provider exchange, plus a coverage report naming the seams that are *not* recorded. Opt-in. || **Audit stream** | `crates/kernel/phoenix-core/src/audit.rs`, `crates/phoenix-storage/src/audit.rs` | A metadata-only, cursor-addressable, append-only record of what Phoenix did, with a stable outcome vocabulary. |
| **Secrets plan** | `crates/compat/security/phoenix-secrets/` | A declarative credential plan: validate everything first, dry run, snapshot, apply, roll back, scrub the plaintext. |
| **Stagger** | `crates/compat/scheduling/phoenix-automations/src/cron.rs` | A recurring top-of-hour cron is staggered by up to five minutes, with the offset derived from the job's identity. |
| **Pacing** | `crates/compat/scheduling/phoenix-automations/src/job.rs`, `service.rs` | A job with pacing bounds may propose its own next check; the proposal is clamped and honoured only after a successful run. |
| **Run receipts** | `migrations/0028_automation_receipts.sql` | A consumed occurrence is never replayed, so a crash cannot run a one-shot twice. |
| **Local endpoint preflight** | `crates/compat/scheduling/phoenix-automations/src/service.rs` | A run that needs a model is skipped, with a reason, when the local provider is not answering. |
| **The silent token** | `crates/hosts/phoenix-cli/src/automation_runtime.rs` | A command that prints only `NO_REPLY` produces a result nobody should see. |
| **Interim acknowledgement** | `crates/plugins/agents/phoenix-agent/src/interim.rs` | A reply that is only "on it" is not a result; the model is asked once more for the actual answer. |
| **Onboarding wizard** | `crates/hosts/phoenix-cli/src/onboard.rs` | `phoenix onboard --wizard` walks the setup one question at a time, with the plugin capability consent. |

The ones that remain open are the ones that need a surface Phoenix does not
have: the channel gateway, the native apps, the canvas, the voice stack, the
computer-use runtime, the cloud multiplayer sessions and the installation
updater.

### 6.1 A note on the provider base URL

The onboarding writes the *root* of a provider's API (`https://api.openai.com`),
because Phoenix's adapter appends the versioned path itself
(`/v1/chat/completions`, `/v1/messages`, `/api/chat`). A base URL that already
ends in `/v1` would produce `/v1/v1/chat/completions`. This was found by the live
verification, which is exactly the reason the reference insists on testing a
candidate before it is saved.
