# Plan JSON Schema Reference

## Status (2026-12-10) — historical/external format

No code in this tree imports this format: no parser for
`title`/`description`/`tasks` with `task_type` exists under `crates/`. The
format below is kept as a historical/external reference. In-tree equivalents:
goal-engine `PlannerOutput`
(`crates/plugins/delegation/phoenix-goal-engine/src/goal_engine/intake.rs`),
orchestrator `PlanTask`
(`crates/plugins/delegation/phoenix-orchestrator/src/projection.rs:10`),
swarm `PlanProposal` (`crates/plugins/delegation/phoenix-swarm/src/types.rs:459`),
and the `update_plan` tool
(`crates/plugins/tools/phoenix-tools/src/lib.rs:3095`). Where the tables
below contradict in-tree code, this status section wins:

- Dependencies are string task keys/ids (`depends_on: Vec<String>`), never
  1-based integers.
- There is no `complexity` field in-tree (goal-engine uses `priority`
  −100..100; swarm `priority` default 5; orchestrator has neither).
- `acceptance` is a singular string in goal-engine/orchestrator; swarm has a
  proposal-level `AcceptanceCriteria` object. No import-time legacy-field
  ignoring exists.
- `task_type` categorisation, the Editing/Active status lifecycle,
  `working_directory` receipt binding and the machine schema's enum (which
  omits `refactor`/`build`/`other` that the text table allows) are not
  implemented in-tree; swarm `ProposalStatus` includes `Draft`
  (`types.rs:435`).

## Minimal Import Format

Only **3 fields required** at the root and **3 per task** for a valid import:

### Root Level (3 fields)
```json
{
  "title": "Plan name",
  "description": "What this plan accomplishes",
  "tasks": [...]
}
```

### Task Level (3 fields per task)
```json
{
  "title": "Task name",
  "description": "What this task does",
  "task_type": "research"
}
```

## Optional Task Fields

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `dependencies` | `string[]` (in-tree) | *(omitted)* | **Optional.** In-tree code uses string task keys/ids (`depends_on`), never 1-based integers; see Status above. The historical format used 1-based indices. |
| `complexity` | *(not in-tree)* | — | No complexity field in-tree; goal-engine uses `priority` (−100..100), swarm uses `priority` (default 5). Historical default was 3 on a 1–5 scale. |
| `acceptance_criteria` | *(historical)* | — | In-tree: `acceptance` singular string (goal-engine/orchestrator) or proposal-level `AcceptanceCriteria` object (swarm). |

## Optional Plan Field

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `working_directory` | `string` | *(omitted)* | **Optional (#1452).** Absolute path to the repo the plan's work executes in. Receipt binding (#1011) verifies claimed commit shas against this repo instead of the session cwd, so cross-repo plans (session in repo A, work in repo B) can carry mechanical commit receipts. Must exist and be absolute; validated on import and on the `init` param (an explicit `init` param overrides a JSON-carried value). Omit for plans executed in the session's own repo. |

## Auto-Generated Fields (Do NOT Provide)

These are always overwritten on import:

### Root Level
- `id` — UUID, regenerated
- `session_id` — UUID, from session
- `status` — set on write: `"Editing"` on `plan init`, `"Active"` on Approve / `/execute` (never `"Draft"`)
- `created_at` — ISO timestamp
- `updated_at` — ISO timestamp  
- `approved_at` — `null` until user Approve on the design track, then an ISO timestamp

### Task Level
- `id` — UUID, auto-minted (do not provide — see Optional Fields note above)
- `order` — 1-based; auto-assigned from array position if omitted (recommended to omit)
- `status` — always `"Pending"`
- `notes` — always `null`
- `retry_count` — always `0`

Legacy fields (`context`, `risks`, `technical_stack`, `test_strategy` at plan level;
`completed_at`, `max_retries`, `artifacts` at task level) were removed
from the schema. They are ignored on import of old plan JSON files.

## task_type Values

Case-insensitive. Examples: `"Research"`, `"research"`, `"RESEARCH"` all work.

| Value | Description |
|-------|-------------|
| `research` | Investigate, explore, understand |
| `edit` | Modify existing code/files |
| `create` | Build new things from scratch |
| `delete` | Remove code/files |
| `test` | Write or run tests |
| `refactor` | Restructure existing code without changing behavior |
| `documentation` | Docs, comments, specs |
| `configuration` | Config, setup, infrastructure |
| `build` | Compile, package, release |
| `other` | Anything that fits no category above (also the default when omitted) |

Fallback: a value outside this table is not rejected. It is preserved verbatim and categorized as `other`.

## Dependencies

Historical format: use **1-based integer indices** (human-friendly). In-tree code uses string keys instead (see Status). **Omit the field when there are no dependencies** — do not write `"dependencies": []`.

```json
"dependencies": [1, 2]        // depends on tasks 1 and 2
"dependencies": [1]            // depends on task 1 only
// (no field at all)           // no dependencies — preferred over []
```

## JSON Schema (Machine-Readable)

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "required": ["title", "description", "tasks"],
  "additionalProperties": true,
  "properties": {
    "title": { "type": "string" },
    "description": { "type": "string" },
    "tasks": {
      "type": "array",
      "minItems": 1,
      "items": {
        "type": "object",
        "required": ["title", "description", "task_type"],
        "additionalProperties": true,
        "properties": {
          "title": { "type": "string" },
          "description": { "type": "string" },
          "task_type": { 
            "type": "string",
            "enum": ["research", "edit", "create", "delete", "test", "documentation", "configuration"],
            "pattern": "^(?i)(research|edit|create|delete|test|documentation|configuration)$"
          },
          "dependencies": {
            "type": "array",
            "items": { "oneOf": [{ "type": "integer", "minimum": 1 }, { "type": "string", "pattern": "^[0-9a-fA-F-]{36}$" }] },
            "default": []
          },
          "complexity": { "type": "integer", "minimum": 1, "maximum": 5, "default": 3 },
          "acceptance_criteria": { "type": "array", "items": { "type": "string" }, "default": [] }
        }
      }
    }
  }
}
```

## Example Minimal Plan

```json
{
  "title": "Add user authentication",
  "description": "Implement login/logout flow with session management",
  "tasks": [
    { "title": "Research auth patterns", "description": "Look at existing auth code and pick a pattern", "task_type": "research" },
    { "title": "Write login handler", "description": "POST /auth/login with password verification", "task_type": "create", "dependencies": [1] },
    { "title": "Add session middleware", "description": "Attach user context to requests", "task_type": "configuration", "dependencies": [2] },
    { "title": "Write auth tests", "description": "Test login, logout, and session expiry", "task_type": "test", "dependencies": [3], "complexity": 2 }
  ]
}
```

## Files

Example plan JSON is shown inline above. (No separate template file was
located in-tree.)
