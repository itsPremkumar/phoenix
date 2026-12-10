# Bot Mode Agents Workspace Foundation Implementation Plan

> **Point-in-time document (2026-12-09).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the foundation of the agent-centric Bot Mode redesign: the agent design tokens and primitives, the roster schema and repository, the roster/sections API, and the roster sidebar wired into a reversible Agents workspace shell.

**Architecture:** Extend the existing Bot Mode frontend (`frontend/src/components/bots`, `lib`, `components/ui.tsx`) with an `agents/` workspace tree, and extend the existing `phoenix-bot` plugin plus one append-only SurrealDB migration. Every existing panel and route is reused; the classic Bot Mode stays behind a toggle.

**Tech Stack:** React 19 + TypeScript + Vite + Tailwind 3 (frontend), Rust workspace + Axum + async-trait (backend), SurrealDB (external server), node:test (frontend tests).

**Spec:** `docs/superpowers/specs/2026-12-09-bot-mode-agents-workspace-design.md`

## Global Constraints

- External SurrealDB only. Never add `kv-mem`, `kv-surrealkv`, `embedded-db` or a local datastore endpoint.
- Backend behavior lives in the `phoenix-bot` plugin. The host only composes, routes and supervises. Extend the canonical plugin contract instead of adding host feature logic.
- New database behavior is a new append-only migration. Never edit `0101`, `0102`, `0103` or `0104`.
- No feature deletion or identifier rename. Routes, plugin IDs, tools and models stay stable. Classic Bot Mode remains reachable through the toggle.
- No `#[allow]`, `#[expect]`, `unsafe`, `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `let _ =` on fallible results, or `catch_unwind` in production code.
- No `@ts-ignore`, `@ts-expect-error`, `as any`, `as unknown as T`, non-null `!` or `eslint-disable` in the frontend.
- Tests are never deleted, skipped or weakened. A filter that matches nothing is a failure.
- Never edit `phoenix.toml`, `.env` or `operator.toml`.
- Frontend verification: run from `frontend/`: `bun run typecheck` and `node --test tests/unit/<file>.test.mjs`.
- Rust verification: `CARGO_TARGET_DIR=C:\phx-t cargo check --workspace --all-targets -j 1`, `CARGO_TARGET_DIR=C:\phx-t cargo clippy --workspace --all-targets -j 1 -- -D warnings`, and `CARGO_TARGET_DIR=C:\phx-t cargo test -p <crate> -j 1`.
- DB-backed tests run through `powershell/tests/Run-IsolatedDbTests.ps1` against an isolated namespace, never the live store.

## Review Focus

- A failed roster read must render as an error with its reason, never as "no agents".
- Hidden agents must stay searchable and must not lose @mentions, group membership or routines.
- Same-named agents on different machines must never share status, chats or settings.
- A stale async roster read must never paint another agent or owner.
- Migration 0105 must be idempotent and must not disturb existing bot rows.
- The roster, tabs and agent cards must be fully keyboard and screen-reader navigable.

---

### Task 1: Agent semantic design tokens

**Files:**
- Modify: `frontend/src/styles/globals.css`
- Modify: `frontend/tailwind.config.cjs`
- Test: `frontend/tests/unit/agent-workspace-tokens.test.mjs`

**Interfaces:**
- Consumes: existing HSL tokens in `globals.css` (`--background`, `--foreground`, `--card`, `--popover`, `--muted-foreground`, `--border`, `--ring`).
- Produces: the `--agent-*` token names below, consumed by Task 2 primitives and Task 5 components.

- [ ] **Step 1: Write the failing test**

```js
// frontend/tests/unit/agent-workspace-tokens.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../../src/styles/globals.css", import.meta.url), "utf8");
const tailwind = readFileSync(new URL("../../tailwind.config.cjs", import.meta.url), "utf8");

const SURFACES = ["canvas", "panel", "card", "raised", "overlay"];
const INK = ["primary", "secondary", "tertiary", "disabled"];
const LINES = ["subtle", "default", "strong", "focus"];
const STATUS = ["online", "busy", "attention", "error", "offline", "paused"];
const ACCENTS = ["1", "2", "3", "4", "5", "6", "7", "8"];

test("agent surface, ink and line tokens are defined", () => {
  for (const name of SURFACES) assert.match(css, new RegExp(`--agent-surface-${name}\\s*:`), name);
  for (const name of INK) assert.match(css, new RegExp(`--agent-ink-${name}\\s*:`), name);
  for (const name of LINES) assert.match(css, new RegExp(`--agent-line-${name}\\s*:`), name);
});

test("agent status and accent tokens are defined", () => {
  for (const name of STATUS) assert.match(css, new RegExp(`--agent-status-${name}\\s*:`), name);
  for (const name of ACCENTS) assert.match(css, new RegExp(`--agent-accent-${name}\\s*:`), name);
});

test("tailwind exposes the agent token groups", () => {
  for (const group of ["surface", "ink", "line", "status", "accent"]) {
    assert.match(tailwind, new RegExp(`agent:\\s*{`), "agent color group");
  }
  assert.match(tailwind, /canvas:\s*"hsl\(var\(--agent-surface-canvas\)\)"/);
  assert.match(tailwind, /online:\s*"hsl\(var\(--agent-status-online\)\)"/);
});
```

- [ ] **Step 2: Run the test and verify it fails**

Run from `frontend/`: `node --test tests/unit/agent-workspace-tokens.test.mjs`
Expected: FAIL with the first missing token name.

- [ ] **Step 3: Add the tokens in `globals.css`**

In `:root` (light), after the existing theme variables:

```css
    /* Agent workspace semantic layer (Bot Mode 2.0). All values are HSL
       triplets like the theme tokens they extend; status and accent tones are
       re-tuned under .dark to keep 4.5:1 on both modes. */
    --agent-surface-canvas: var(--background);
    --agent-surface-panel: var(--card);
    --agent-surface-card: var(--card);
    --agent-surface-raised: var(--popover);
    --agent-surface-overlay: var(--popover);
    --agent-ink-primary: var(--foreground);
    --agent-ink-secondary: var(--muted-foreground);
    --agent-ink-tertiary: var(--muted-foreground);
    --agent-ink-disabled: var(--muted-foreground);
    --agent-line-subtle: var(--border);
    --agent-line-default: var(--border);
    --agent-line-strong: var(--border);
    --agent-line-focus: var(--ring);
    --agent-status-online: 152 60% 32%;
    --agent-status-busy: 217 91% 45%;
    --agent-status-attention: 32 95% 38%;
    --agent-status-error: 0 72% 45%;
    --agent-status-offline: 220 9% 40%;
    --agent-status-paused: 45 93% 32%;
    --agent-accent-1: 221 83% 53%;
    --agent-accent-2: 262 83% 58%;
    --agent-accent-3: 330 81% 60%;
    --agent-accent-4: 0 72% 51%;
    --agent-accent-5: 25 95% 53%;
    --agent-accent-6: 45 93% 47%;
    --agent-accent-7: 152 60% 40%;
    --agent-accent-8: 189 94% 43%;
```

In `.dark`, override only the tones that need a lighter step:

```css
    --agent-status-online: 152 60% 55%;
    --agent-status-busy: 217 91% 65%;
    --agent-status-attention: 38 92% 60%;
    --agent-status-error: 0 72% 65%;
    --agent-status-offline: 220 9% 65%;
    --agent-status-paused: 45 93% 58%;
    --agent-accent-1: 217 91% 65%;
    --agent-accent-2: 262 83% 70%;
    --agent-accent-3: 330 81% 70%;
    --agent-accent-4: 0 72% 65%;
    --agent-accent-5: 25 95% 62%;
    --agent-accent-6: 45 93% 58%;
    --agent-accent-7: 152 60% 55%;
    --agent-accent-8: 189 94% 55%;
```

- [ ] **Step 4: Map the tokens in `tailwind.config.cjs`**

Inside `theme.extend.colors`, add:

```js
        agent: {
          surface: {
            canvas: "hsl(var(--agent-surface-canvas))",
            panel: "hsl(var(--agent-surface-panel))",
            card: "hsl(var(--agent-surface-card))",
            raised: "hsl(var(--agent-surface-raised))",
            overlay: "hsl(var(--agent-surface-overlay))",
          },
          ink: {
            primary: "hsl(var(--agent-ink-primary))",
            secondary: "hsl(var(--agent-ink-secondary))",
            tertiary: "hsl(var(--agent-ink-tertiary))",
            disabled: "hsl(var(--agent-ink-disabled))",
          },
          line: {
            subtle: "hsl(var(--agent-line-subtle))",
            default: "hsl(var(--agent-line-default))",
            strong: "hsl(var(--agent-line-strong))",
            focus: "hsl(var(--agent-line-focus))",
          },
          status: {
            online: "hsl(var(--agent-status-online))",
            busy: "hsl(var(--agent-status-busy))",
            attention: "hsl(var(--agent-status-attention))",
            error: "hsl(var(--agent-status-error))",
            offline: "hsl(var(--agent-status-offline))",
            paused: "hsl(var(--agent-status-paused))",
          },
          accent: {
            1: "hsl(var(--agent-accent-1))",
            2: "hsl(var(--agent-accent-2))",
            3: "hsl(var(--agent-accent-3))",
            4: "hsl(var(--agent-accent-4))",
            5: "hsl(var(--agent-accent-5))",
            6: "hsl(var(--agent-accent-6))",
            7: "hsl(var(--agent-accent-7))",
            8: "hsl(var(--agent-accent-8))",
          },
        },
```

- [ ] **Step 5: Run the test and verify it passes**

Run from `frontend/`: `node --test tests/unit/agent-workspace-tokens.test.mjs`
Expected: PASS, 3 tests.

- [ ] **Step 6: Typecheck**

Run from `frontend/`: `bun run typecheck`
Expected: exit 0.

- [ ] **Step 7: Commit**

```bash
git add frontend/src/styles/globals.css frontend/tailwind.config.cjs frontend/tests/unit/agent-workspace-tokens.test.mjs
git commit -m "feat(frontend): add agent workspace semantic design tokens"
```

---

### Task 2: Shared agent UI primitives

**Files:**
- Create: `frontend/src/components/agents/shared/types.ts`
- Create: `frontend/src/components/agents/shared/AgentAvatar.tsx`
- Create: `frontend/src/components/agents/shared/StatusDot.tsx`
- Create: `frontend/src/components/agents/shared/AttentionBadge.tsx`
- Create: `frontend/src/components/agents/shared/AgentCard.tsx`
- Create: `frontend/src/components/agents/shared/MachineGroup.tsx`
- Create: `frontend/src/components/agents/shared/index.ts`
- Test: `frontend/tests/unit/agent-primitives.test.mjs`

**Interfaces:**
- Consumes: Task 1 tokens (`agent-surface-*`, `agent-ink-*`, `agent-status-*`).
- Produces: `AgentStatus`, `AttentionKind`, `AgentRosterItem`, and the components consumed by Task 5.

```ts
export type AgentStatus = "online" | "busy" | "attention" | "error" | "offline" | "paused";
export type AttentionKind = "approval" | "input" | "failure" | "running" | "unread";
export interface AgentRosterItem {
  name: string;
  displayName: string;
  title: string | null;
  description: string | null;
  avatar: string | null;
  status: AgentStatus;
  statusReported: boolean;
  machine: string | null;
  sectionId: string | null;
  hidden: boolean;
  pinned: boolean;
  isDefault: boolean;
  sortOrder: number;
  unreadCount: number | null;
  attentionKind: AttentionKind | null;
  lastActive: string | null;
}
```

- [ ] **Step 1: Write the failing test**

```js
// frontend/tests/unit/agent-primitives.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../../src/components/agents/shared/${path}`, import.meta.url), "utf8");

test("shared agent types are exported", () => {
  const types = read("types.ts");
  for (const name of ["AgentStatus", "AttentionKind", "AgentRosterItem"]) {
    assert.match(types, new RegExp(`export (type|interface) ${name}`), name);
  }
});

test("status dot never relies on color alone", () => {
  const dot = read("StatusDot.tsx");
  assert.match(dot, /role="img"/);
  assert.match(dot, /aria-label=/);
});

test("attention badge caps its count and names its kind", () => {
  const badge = read("AttentionBadge.tsx");
  assert.match(badge, /99\+/);
  assert.match(badge, /aria-label=/);
});

test("agent card is a real keyboard target", () => {
  const card = read("AgentCard.tsx");
  assert.match(card, /<button|role="button"/);
  assert.match(card, /onKeyDown|type="button"/);
});

test("machine group exposes a disclosure", () => {
  const group = read("MachineGroup.tsx");
  assert.match(group, /aria-expanded=/);
});
```

- [ ] **Step 2: Run the test and verify it fails**

Run from `frontend/`: `node --test tests/unit/agent-primitives.test.mjs`
Expected: FAIL, file not found.

- [ ] **Step 3: Implement the primitives**

Create the six files under `frontend/src/components/agents/shared/` with these exact props:

```ts
// AgentAvatar
export function AgentAvatar(props: { name: string; label?: string; size?: "sm" | "md" | "lg"; className?: string }): JSX.Element
// StatusDot
export function StatusDot(props: { status: AgentStatus; label?: string; className?: string }): JSX.Element
// AttentionBadge
export function AttentionBadge(props: { count: number; kind?: AttentionKind; className?: string }): JSX.Element
// AgentCard
export function AgentCard(props: { agent: AgentRosterItem; active?: boolean; onOpen: (agent: AgentRosterItem) => void; onMenu?: (agent: AgentRosterItem) => void; children?: ReactNode }): JSX.Element
// MachineGroup
export function MachineGroup(props: { name: string; status?: AgentStatus; count: number; collapsed?: boolean; onToggle?: () => void; children: ReactNode }): JSX.Element
```

Rules: use `cn` from the existing utility if present; use only `bg-agent-*`, `text-agent-*`, `border-agent-*` classes; avatar initials fall back to the first two letters of the name; unread `null` renders nothing (not zero); attention count > 99 renders `99+`; every status dot has an `aria-label` such as "Online" or "Status not reported"; the card is a `button` or has `role="button"`, `tabIndex={0}` and an Enter/Space handler.

- [ ] **Step 4: Export from `index.ts`**

Export every type and component listed above.

- [ ] **Step 5: Run the test and verify it passes**

Run from `frontend/`: `node --test tests/unit/agent-primitives.test.mjs`
Expected: PASS, 5 tests.

- [ ] **Step 6: Typecheck**

Run from `frontend/`: `bun run typecheck`
Expected: exit 0.

- [ ] **Step 7: Commit**

```bash
git add frontend/src/components/agents/shared frontend/tests/unit/agent-primitives.test.mjs
git commit -m "feat(frontend): add shared agent UI primitives"
```

---

### Task 3: Roster schema, records and repository

**Files:**
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0105_agent_workspace.surql`
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs` (append after version 104)
- Modify: `crates/platform/storage/phoenix-storage-records/src/records/workforce_surface.rs`
- Create: `crates/platform/storage/phoenix-storage-contracts/src/contracts/bot_roster_repository.rs`
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/contracts/mod.rs`
- Create: `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/bot_roster_repository.rs`
- Modify: `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/mod.rs` and the crate's `lib.rs` exports (follow the existing `bot_config_repository` wiring exactly)
- Test: `tests/crates/phoenix-storage-surrealdb/bot_roster_repository.rs` (follow the existing `bot_config_repository.rs` test harness and registration)

**Interfaces:**
- Consumes: `SurrealCoreStore`, `value()`, `storage_repo_new!`, the `BotConfigRepository` patterns.
- Produces: `BotSectionRow`, `BotRosterRow`, `BotRosterRepository` for Task 4.

```rust
pub struct BotSectionRow {
    pub id: String,
    pub name: String,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}
pub struct BotRosterRow {
    pub bot_name: String,
    pub section_id: Option<String>,
    pub hidden: bool,
    pub pinned: bool,
    pub sort_order: i64,
    pub is_default: bool,
    pub title: Option<String>,
    pub description: Option<String>,
    pub updated_at: String,
}

#[async_trait]
pub trait BotRosterRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRosterRepository>;
    async fn list_sections(&self) -> Result<Vec<BotSectionRow>>;
    async fn upsert_section(&self, row: &BotSectionRow) -> Result<()>;
    async fn delete_section(&self, id: &str) -> Result<bool>;
    async fn list_roster(&self) -> Result<Vec<BotRosterRow>>;
    async fn get_roster(&self, bot_name: &str) -> Result<Option<BotRosterRow>>;
    async fn upsert_roster(&self, row: &BotRosterRow) -> Result<()>;
    async fn set_default(&self, bot_name: &str) -> Result<()>;
}
```

- [ ] **Step 1: Write the failing DB test**

Follow `tests/crates/phoenix-storage-surrealdb/bot_config_repository.rs` exactly for harness setup. Assert:
1. `upsert_roster` then `get_roster` round-trips every field.
2. `list_roster` returns only this owner's rows (insert one row under another owner and assert it is absent).
3. `upsert_section` twice with the same name updates instead of duplicating (`list_sections().len() == 1`).
4. `delete_section` returns true, then false on the second call, and does not touch roster rows.
5. `set_default("a")` then `set_default("b")` leaves exactly one row with `is_default == true`.
6. `upsert_roster` twice for the same bot leaves one row.

- [ ] **Step 2: Run it and verify it fails**

Run: `powershell -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1`
Expected: FAIL, `bot_roster` / `bot_section` not defined or repository missing.

- [ ] **Step 3: Create migration `0105_agent_workspace.surql`**

```surql
-- Phoenix schema migration: 0105_agent_workspace.surql
-- Agent workspace presentation state: user sections and a typed roster row per
-- (owner, bot). Append-only; 0101-0104 are never edited.
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_section SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_section TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_section TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE bot_section TYPE string;
    DEFINE FIELD IF NOT EXISTS sort_order ON TABLE bot_section TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_section TYPE datetime DEFAULT time::now();
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_section TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS bot_section_owner_name ON TABLE bot_section FIELDS owner_id, name UNIQUE;

-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_roster SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE bot_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS section_id ON TABLE bot_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS hidden ON TABLE bot_roster TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS pinned ON TABLE bot_roster TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS sort_order ON TABLE bot_roster TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS is_default ON TABLE bot_roster TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS title ON TABLE bot_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS description ON TABLE bot_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_roster TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS bot_roster_owner_bot ON TABLE bot_roster FIELDS owner_id, bot_name UNIQUE;
    DEFINE INDEX IF NOT EXISTS bot_roster_owner_section ON TABLE bot_roster FIELDS owner_id, section_id, sort_order;
```

- [ ] **Step 4: Register the migration**

In `migrations.rs`, append after the version 104 line, keeping the same format:

```rust
    MigrationFile { version: 105, name: "0105_agent_workspace", content: include_str!("../migrations/0105_agent_workspace.surql"), kind: MigrationKind::Base },
```

- [ ] **Step 5: Add records, contract and repository**

- Add `BotSectionRow` and `BotRosterRow` to `workforce_surface.rs` with the same derives as `BotModelConfigRow`.
- Add the trait above in `bot_roster_repository.rs`, re-export it from `contracts/mod.rs`.
- Implement `SurrealBotRosterRepository` in the misc repos following `SurrealBotConfigRepository` exactly: `storage_repo_new!`, a `RecordId` helper, owner-scoped queries with `query_with` / `execute_with`, and `Self::err`.
- `set_default` must run one statement that unsets `is_default` for the owner then sets it for the named bot, so two rows can never be default.

- [ ] **Step 6: Run the DB test and verify it passes**

Run: `powershell -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1`
Expected: PASS, including the six assertions in Step 1.

- [ ] **Step 7: Rust gates**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-storage-schema -p phoenix-storage-records -p phoenix-storage-contracts -p phoenix-storage-misc-repos -j 1`
Expected: exit 0. Then `cargo clippy -p phoenix-storage-misc-repos -p phoenix-storage-contracts -j 1 -- -D warnings`
Expected: exit 0.

- [ ] **Step 8: Commit**

```bash
git add crates/platform/storage/phoenix-storage-schema crates/platform/storage/phoenix-storage-records crates/platform/storage/phoenix-storage-contracts crates/platform/storage/phoenix-storage-misc-repos tests/crates/phoenix-storage-surrealdb/bot_roster_repository.rs
git commit -m "feat(storage): add agent workspace roster schema and repository"
```

---

### Task 4: Roster and sections API in the phoenix-bot plugin

**Files:**
- Modify: `crates/plugins/work/phoenix-bot/src/api/router.rs`
- Modify: `crates/plugins/work/phoenix-bot/src/api/handlers.rs`
- Modify: `crates/plugins/work/phoenix-bot/src/services/bot_service.rs`
- Modify: `crates/plugins/work/phoenix-bot/src/storage/repository.rs`
- Modify: `crates/plugins/work/phoenix-bot/src/storage/surrealdb.rs`

**Interfaces:**
- Consumes: `BotRosterRepository`, `BotSectionRow`, `BotRosterRow` from Task 3.
- Produces: the HTTP contract consumed by Task 5.

```
GET    /api/bots/roster            -> { agents: RosterAgent[], sections: Section[], hidden_count: number, read_at: string }
PATCH  /api/bots/{id}/roster       body { section_id?, hidden?, pinned?, sort_order?, is_default? } -> RosterAgent
GET    /api/bot-sections           -> Section[]
POST   /api/bot-sections           body { name } -> Section
PATCH  /api/bot-sections/{id}      body { name?, sort_order? } -> Section
DELETE /api/bot-sections/{id}      -> 204

RosterAgent = { name, section_id, hidden, pinned, sort_order, is_default }
Section     = { id, name, sort_order }
```

- [ ] **Step 1: Write the failing service test**

In `bot_service.rs` `#[cfg(test)]`, use the existing fake-repository pattern. Assert:
1. `patch_roster` with `{ hidden: true }` preserves the other stored fields.
2. `set_default` through the service leaves exactly one default.
3. A repository error is returned as `Err`, never as an empty roster.
4. Two service instances scoped to different owners never see each other's roster rows.

- [ ] **Step 2: Run it and verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-bot -j 1 roster`
Expected: FAIL, method not found.

- [ ] **Step 3: Add storage methods**

Extend the `BotStorageRepository` trait in `storage/repository.rs` with the roster/section methods it needs, and implement them in `surrealdb.rs` by delegating to the storage facade's `BotRosterRepository`. Do not duplicate SQL in the plugin.

- [ ] **Step 4: Add service methods**

```rust
pub async fn list_roster(&self) -> Result<RosterSnapshot, String>;
pub async fn patch_roster(&self, bot: &str, patch: RosterPatch) -> Result<BotRosterRow, String>;
pub async fn list_sections(&self) -> Result<Vec<BotSectionRow>, String>;
pub async fn create_section(&self, name: &str) -> Result<BotSectionRow, String>;
pub async fn update_section(&self, id: &str, name: Option<&str>, sort_order: Option<i64>) -> Result<BotSectionRow, String>;
pub async fn delete_section(&self, id: &str) -> Result<bool, String>;
```

`RosterSnapshot` joins `list_roster()` with the bots the service already lists, so an existing bot with no roster row appears with defaults (`hidden: false`, `pinned: false`, `section_id: null`). A bot with no roster row is never dropped from the snapshot. A failed roster read is an error, never an empty list.

- [ ] **Step 5: Add handlers and routes**

Add the six routes to `router.rs` in the order shown above. Handlers return 404 for an unknown bot/section, 400 for a malformed body or blank section name, and 502 with the repository reason for a storage failure. `DELETE` returns 204.

- [ ] **Step 6: Run the tests and verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-bot -j 1`
Expected: PASS, including the four assertions in Step 1.

- [ ] **Step 7: Clippy**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo clippy -p phoenix-bot -j 1 -- -D warnings`
Expected: exit 0.

- [ ] **Step 8: Commit**

```bash
git add crates/plugins/work/phoenix-bot
git commit -m "feat(bot-plugin): add roster and section API"
```

---

### Task 5: Frontend roster client and sidebar

**Files:**
- Create: `frontend/src/lib/agent-roster.ts`
- Create: `frontend/src/components/agents/roster/AgentRosterSidebar.tsx`
- Create: `frontend/src/components/agents/roster/AgentRosterTree.tsx`
- Test: `frontend/tests/unit/agent-roster.test.mjs`

**Interfaces:**
- Consumes: Task 2 primitives and the Task 4 HTTP contract.
- Produces: `fetchAgentRoster`, `updateAgentRoster`, `createAgentSection`, `renameAgentSection`, `deleteAgentSection`, and `<AgentRosterSidebar snapshot selected onSelect onCreate onRefresh />`.

```ts
export interface AgentSection { id: string; name: string; sortOrder: number; }
export interface AgentRosterSnapshot {
  agents: AgentRosterItem[]; sections: AgentSection[]; hiddenCount: number; readAt: string;
}
export async function fetchAgentRoster(): Promise<AgentRosterSnapshot>;
export async function updateAgentRoster(name: string, patch: Partial<Pick<AgentRosterItem, "sectionId" | "hidden" | "pinned" | "sortOrder" | "isDefault">>): Promise<AgentRosterItem>;
```

- [ ] **Step 1: Write the failing test**

```js
// frontend/tests/unit/agent-roster.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../../src/${path}`, import.meta.url), "utf8");

test("roster client maps the API contract and never invents counts", () => {
  const src = read("lib/agent-roster.ts");
  assert.match(src, /export async function fetchAgentRoster/);
  assert.match(src, /unread_count/);
  assert.match(src, /hidden_count/);
  assert.match(src, /section_id/);
});

test("sidebar renders machines, sections, pinned chats and hidden agents", () => {
  const src = read("components/agents/roster/AgentRosterSidebar.tsx");
  for (const label of ["Pinned", "Hidden agents", "Agents", "New agent"]) {
    assert.match(src, new RegExp(label), label);
  }
  assert.match(src, /aria-label="Agent roster"/);
});

test("a failed read is an error, not an empty roster", () => {
  const src = read("components/agents/roster/AgentRosterSidebar.tsx");
  assert.match(src, /readError|error/);
  assert.doesNotMatch(src, /agents\.length === 0 \? "No agents"/);
});

test("hidden agents stay in search", () => {
  const tree = read("components/agents/roster/AgentRosterTree.tsx");
  assert.match(tree, /hidden/);
  assert.match(tree, /filter/);
});
```

- [ ] **Step 2: Run it and verify it fails**

Run from `frontend/`: `node --test tests/unit/agent-roster.test.mjs`
Expected: FAIL, files not found.

- [ ] **Step 3: Implement the client**

Follow the existing `frontend/src/lib/bot-settings.ts` client pattern (shared `createApiClient`, typed parsers, error body extraction). Map snake_case from the API to camelCase in the view model. Keep `unreadCount` as `number | null`: `null` means not reported and must stay `null`.

- [ ] **Step 4: Implement the sidebar**

`AgentRosterSidebar` renders, in order: search field, filter/sort row, attention inbox, pinned section, for each machine a `MachineGroup`, inside it each section (plus Unassigned) with agent cards, then the hidden-agents drawer, then a footer with New agent. `AgentRosterTree` owns the filtering; hidden agents are included when the query is non-empty. Empty, loading and error states are distinct: "No agents yet", skeleton, and "Could not read the roster: <reason>" with Retry.

- [ ] **Step 5: Run the test and verify it passes**

Run from `frontend/`: `node --test tests/unit/agent-roster.test.mjs`
Expected: PASS, 4 tests.

- [ ] **Step 6: Typecheck**

Run from `frontend/`: `bun run typecheck`
Expected: exit 0.

- [ ] **Step 7: Commit**

```bash
git add frontend/src/lib/agent-roster.ts frontend/src/components/agents/roster frontend/tests/unit/agent-roster.test.mjs
git commit -m "feat(frontend): add agent roster client and sidebar"
```

---

### Task 6: Agents workspace shell and classic toggle

**Files:**
- Create: `frontend/src/components/agents/shell/AgentsWorkspace.tsx`
- Create: `frontend/src/components/agents/shell/AgentsWorkspaceRail.tsx`
- Modify: `frontend/src/components/ChatView.tsx` (where `BotGallery` is rendered, around line 3782)
- Test: `frontend/tests/unit/agent-workspace-shell.test.mjs`

**Interfaces:**
- Consumes: `AgentRosterSidebar` from Task 5 and the existing `BotGallery` and `/bots/:name` route.
- Produces: `<AgentsWorkspace onSelectAgent={...} onOpenAgentPage={...} />` and the reversible preference `agents.workspace_v2`.

- [ ] **Step 1: Write the failing test**

```js
// frontend/tests/unit/agent-workspace-shell.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const shell = readFileSync(new URL("../../src/components/agents/shell/AgentsWorkspace.tsx", import.meta.url), "utf8");
const chat = readFileSync(new URL("../../src/components/ChatView.tsx", import.meta.url), "utf8");

test("the workspace keeps the classic gallery reachable", () => {
  assert.match(shell, /BotGallery/);
  assert.match(shell, /Classic/);
});
test("the workspace hosts the roster and a stage", () => {
  assert.match(shell, /AgentRosterSidebar/);
  assert.match(shell, /children|stage/);
});
test("ChatView renders the new workspace behind the preference", () => {
  assert.match(chat, /AgentsWorkspace/);
  assert.match(chat, /agents\.workspace_v2/);
});
test("the rail names its destinations and is keyboard reachable", () => {
  const rail = readFileSync(new URL("../../src/components/agents/shell/AgentsWorkspaceRail.tsx", import.meta.url), "utf8");
  for (const label of ["Inbox", "Agents", "Group chats", "Routines", "Fleet"]) {
    assert.match(rail, new RegExp(label), label);
  }
  assert.match(rail, /aria-label=/);
});
```

- [ ] **Step 2: Run it and verify it fails**

Run from `frontend/`: `node --test tests/unit/agent-workspace-shell.test.mjs`
Expected: FAIL, files not found.

- [ ] **Step 3: Implement the rail and shell**

The rail is a `<nav aria-label="Agent workspace">` with icon buttons and visible labels (Inbox, Agents, Group chats, Routines, Runs, Fleet, Settings) plus New agent at the end. The shell renders a three-column grid: rail, roster sidebar, stage. The stage shows the selected agent's existing detail content or an empty state with New agent. A "Classic Bot Mode" button swaps back to `BotGallery`.

- [ ] **Step 4: Wire it into ChatView**

At the `BotGallery` render site, read the preference with the existing `readServerPreference("agents.workspace_v2")`; default is `false` (classic) for this first release. When true render `<AgentsWorkspace />`; when false render the existing `<BotGallery />` unchanged. Do not remove or rename any existing prop or import.

- [ ] **Step 5: Run the test and verify it passes**

Run from `frontend/`: `node --test tests/unit/agent-workspace-shell.test.mjs`
Expected: PASS, 4 tests.

- [ ] **Step 6: Typecheck and run the full frontend unit suite**

Run from `frontend/`: `bun run typecheck` then `node --test tests/unit/*.test.mjs`
Expected: exit 0 and every test file passing. A filter that matches nothing is a failure.

- [ ] **Step 7: Commit**

```bash
git add frontend/src/components/agents/shell frontend/src/components/ChatView.tsx frontend/tests/unit/agent-workspace-shell.test.mjs
git commit -m "feat(frontend): add reversible agents workspace shell"
```

---

### Task 7: Foundation verification gate

**Files:** none (verification only).

- [ ] **Step 1: Frontend gate**

Run from `frontend/`: `bun run typecheck` and `node --test tests/unit/*.test.mjs`
Expected: exit 0; report the test count.

- [ ] **Step 2: Rust gate**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check --workspace --all-targets -j 1`
Expected: exit 0.

- [ ] **Step 3: Clippy gate**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo clippy --workspace --all-targets -j 1 -- -D warnings`
Expected: exit 0.

- [ ] **Step 4: DB gate**

Run: `powershell -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1`
Expected: exit 0.

- [ ] **Step 5: Record evidence**

Write the exact commands and exit codes into `.superpowers/sdd/2026-12-09-bot-mode-agents-workspace-foundation/progress.md` (create the folder if needed) and in the final report. Do not claim success from source reading alone.
