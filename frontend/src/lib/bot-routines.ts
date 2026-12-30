import { asRecord, optBool, optNum, optStr } from "./api-envelope";
import { get, send } from "./http";

/**
 * Bot routines: `GET`/`POST /api/bots/{name}/routines` and
 * `DELETE /api/bots/{name}/routines/{routine}`.
 *
 * A routine is the bot-shaped face of ONE scheduled task, and two stores each
 * answer half of it:
 *
 *   - the profile owns the routine record (name, schedule label, action, the
 *     id of the task it was created as);
 *   - the scheduler owns the task (`status`, next run, last run / error), which
 *     is why the route joins the two server-side and why this client keeps
 *     them apart: `task: null` renders as "no task recorded", never as an
 *     unscheduled routine.
 *
 * The detail page's honesty contract applies here: a field the Gateway did not
 * send is `null` ("not reported"), never `""` / `0` / `false`, and a payload
 * that carried no `routines` key at all stays `null` — distinct from a list the
 * server sent empty.
 */

export interface BotRoutineTask {
  id: string | null;
  /** Task lifecycle, verbatim (`enabled` / `paused` / whatever a newer build says). */
  status: string | null;
  next_run_at: string | null;
  last_run_at: string | null;
  last_run_id: string | null;
  last_error: string | null;
  /** The scheduler's own count; `null` when the server omitted it. */
  run_count: number | null;
}

export interface BotRoutine {
  name: string;
  /** Server-derived display label ("cron: …" / "every 600s") — `null` when omitted. */
  schedule: string | null;
  action: string | null;
  /**
   * The profile flag recorded at creation. The LIVE answer is `task.status`;
   * a paused task does not rewrite the profile record, so this must never be
   * rendered as the current state.
   */
  enabled: boolean | null;
  /** The scheduled task this routine was created as; `null` when none recorded. */
  task_id: string | null;
  /** The task's owner — the account whose scheduled-tasks list carries it. */
  owner_user_id: string | null;
  schedule_type: string | null;
  schedule_spec: Record<string, unknown> | null;
  timezone: string | null;
  /** The live task, or `null` when no task is recorded for this routine. */
  task: BotRoutineTask | null;
  /** The server's own words when the joined task read failed. */
  task_error: string | null;
  /** Ordered steps the routine delivers, or `null` when the server omitted them. */
  steps: string[] | null;
  /** The stored routine state verbatim (`active` / `paused` / ...), or `null`. */
  state: string | null;
}

export interface BotRoutines {
  bot: string | null;
  /** `null` when the Gateway sent no `routines` key (≠ "this bot has none"). */
  routines: BotRoutine[] | null;
}

/** One routine creation, as the route accepts it. */
export interface BotRoutineDraft {
  name: string;
  action: string;
  schedule_type: "cron" | "interval";
  cron?: string;
  interval_seconds?: number;
  timezone: string;
}

/** The create answer: the stored routine and the task it was created as. */
export interface BotRoutineCreated {
  routine: BotRoutine | null;
  task: BotRoutineTask | null;
}

/** The delete answer: what was removed, and what happened to the task. */
export interface BotRoutineDeleted {
  routine: string | null;
  removed: boolean | null;
  /**
   * The server's own word for the task's disposal: `"deleted"`, `"not_found"`
   * (already gone), `"no_task_recorded"`, `"owner_not_recorded"` (left in
   * place on purpose) — passed through verbatim, never folded into a boolean.
   */
  task_deletion: string | null;
}

/** Map the joined task record (exported for tests). `null` when not a record. */
export function normalizeRoutineTask(raw: unknown): BotRoutineTask | null {
  const row = asRecord(raw);
  if (row === null) return null;
  return {
    id: optStr(row["id"]),
    status: optStr(row["status"]),
    next_run_at: optStr(row["next_run_at"]),
    last_run_at: optStr(row["last_run_at"]),
    last_run_id: optStr(row["last_run_id"]),
    last_error: optStr(row["last_error"]),
    run_count: optNum(row["run_count"]),
  };
}

/** Map one routine record (exported for tests). `null` when it is not a record. */
export function normalizeBotRoutine(raw: unknown): BotRoutine | null {
  const row = asRecord(raw);
  if (row === null) return null;
  // Rust routine_json emits {id,name,steps,trigger,state,runs,...} — the flat
  // row. Older shapes carried schedule/action/enabled directly. Accept both.
  const steps = row["steps"];
  const action = optStr(row["action"]) ?? (Array.isArray(steps) ? optStr(steps[0]) : undefined);
  const trigger = asRecord(row["trigger"]) ?? {};
  const spec = asRecord(trigger["spec"]) ?? asRecord(row["schedule_spec"]);
  // The flat row may carry schedule_type; routines created by this panel put it
  // inside the trigger (`{schedule_type, spec, timezone}`), so read that too
  // before deriving from the spec or the trigger kind.
  const scheduleType =
    optStr(row["schedule_type"]) ??
    optStr(trigger["schedule_type"]) ??
    (trigger["cron"] !== undefined || spec?.["cron"] !== undefined
      ? "cron"
      : optStr(trigger["kind"]));
  return {
    // A nameless row is kept rather than dropped so a malformed entry cannot
    // silently shrink the list; the page renders the blank verbatim.
    name: optStr(row["name"]) ?? "",
    // `schedule` is the stored human label only; derivation from the spec is
    // routineScheduleLine's job. Deriving here broke its cron: fallback.
    schedule: optStr(row["schedule"]),
    action: action ?? null,
    enabled:
      row["enabled"] !== undefined ? optBool(row["enabled"]) : optStr(row["state"]) === "active",
    task_id: optStr(row["task_id"]),
    owner_user_id: optStr(row["owner_user_id"]),
    schedule_type: scheduleType,
    schedule_spec: spec,
    timezone: optStr(row["timezone"]) ?? optStr(trigger["timezone"]) ?? null,
    task: normalizeRoutineTask(row["task"]),
    task_error: optStr(row["task_error"]),
    // The flat routine_json carries these; an absent field is null, never a
    // fabricated empty step list or an invented "active" state.
    steps: Array.isArray(row["steps"]) ? row["steps"].map((step) => String(step)) : null,
    state: optStr(row["state"]),
  };
}

/** Map `GET /api/bots/{name}/routines` (exported for tests). */
export function normalizeBotRoutines(raw: unknown): BotRoutines {
  const row = asRecord(raw);
  const list = row !== null && Array.isArray(row["routines"]) ? row["routines"] : null;
  return {
    bot: row === null ? null : optStr(row["bot_name"]),
    routines:
      list === null
        ? null
        : list
            .map(normalizeBotRoutine)
            .filter((routine): routine is BotRoutine => routine !== null),
  };
}

/** Read a bot's routines with their live task state. */
export async function listBotRoutines(name: string): Promise<BotRoutines> {
  return normalizeBotRoutines(await get<unknown>(`/bots/${encodeURIComponent(name)}/routines`));
}

/**
 * Create one routine: a duplicate name is REFUSED by the server (409) rather
 * than silently replaced, so the error surfaces here unchanged.
 */
export async function createBotRoutine(
  name: string,
  draft: BotRoutineDraft,
): Promise<BotRoutineCreated> {
  // Rust CreateRoutine expects {name, steps:[String], trigger:Value}. The old
  // action/schedule_type/schedule_spec keys were silently dropped by serde,
  // so every new routine was stored with empty steps and never ran.
  const schedule_spec =
    draft.schedule_type === "cron"
      ? { cron: draft.cron }
      : { every_seconds: draft.interval_seconds };
  const body: Record<string, unknown> = {
    name: draft.name,
    steps: [draft.action],
    trigger: { schedule_type: draft.schedule_type, spec: schedule_spec, timezone: draft.timezone },
  };
  const raw = await send<Record<string, unknown>>(
    `/bots/${encodeURIComponent(name)}/routines`,
    "POST",
    body,
  );
  const row = asRecord(raw);
  // create_bot_routine returns the flat routine_json (not {routine, task}).
  return {
    routine: normalizeBotRoutine(row?.["routine"] ?? row),
    task: normalizeRoutineTask(row?.["task"] ?? null),
  };
}

/** Remove a routine and retire its scheduled task (in that order of proof). */
export async function deleteBotRoutine(name: string, routine: string): Promise<BotRoutineDeleted> {
  const raw = await send<Record<string, unknown>>(
    `/bots/${encodeURIComponent(name)}/routines/${encodeURIComponent(routine)}`,
    "DELETE",
  );
  const row = asRecord(raw);
  return {
    routine: row === null ? null : optStr(row["routine"]),
    removed: row === null ? null : optBool(row["removed"]),
    task_deletion: row === null ? null : optStr(row["task_deletion"]),
  };
}

/** The keys `PATCH /api/bots/{bot}/routines/{name}` accepts (UpdateRoutine). */
export interface BotRoutinePatch {
  steps?: string[];
  trigger?: Record<string, unknown>;
  state?: string;
}

/**
 * Unwrap one routine record from the envelopes the route can answer with:
 * the live flat `routine_json`, `{routine: {...}}`, or `{data: {...}}`.
 * Returns null for anything that is not a record, so callers can refuse an
 * unreadable answer instead of inventing an empty routine.
 */
function routineFromEnvelope(raw: unknown): BotRoutine | null {
  const envelope = asRecord(raw);
  if (envelope === null) return null;
  const nested = asRecord(envelope["routine"]) ?? asRecord(envelope["data"]);
  return normalizeBotRoutine(nested ?? envelope);
}

/**
 * Read one routine (`GET /api/bots/{bot}/routines/{name}`).
 *
 * The list route is a projection; this is the stored record, including the
 * ordered `steps` and the routine's own `state`, which is what an edit form
 * must start from. An unreadable answer rejects rather than rendering a
 * blank-but-valid routine.
 */
export async function getBotRoutine(name: string, routineName: string): Promise<BotRoutine> {
  const raw = await get<unknown>(
    `/bots/${encodeURIComponent(name)}/routines/${encodeURIComponent(routineName)}`,
  );
  const routine = routineFromEnvelope(raw);
  if (routine === null) throw new Error("The server returned an unreadable routine.");
  return routine;
}

/**
 * Update one routine (`PATCH /api/bots/{bot}/routines/{name}`).
 *
 * Only the keys the caller actually changed are sent: the route's `UpdateRoutine`
 * denies unknown fields, so a `state: undefined` must never reach the body. An
 * empty patch is refused locally because the Gateway would reject it anyway and
 * a silent no-op would look like a successful save. The server's answer is
 * mapped back, so the caller shows what was stored rather than what was typed.
 */
export async function updateBotRoutine(
  name: string,
  routineName: string,
  patch: BotRoutinePatch,
): Promise<BotRoutine> {
  const body: Record<string, unknown> = {};
  if (patch.steps !== undefined) body["steps"] = patch.steps;
  if (patch.trigger !== undefined) body["trigger"] = patch.trigger;
  if (patch.state !== undefined) body["state"] = patch.state;
  if (Object.keys(body).length === 0) {
    throw new Error("Refusing to send an empty routine update: the Gateway rejects it as invalid.");
  }
  const raw = await send<unknown>(
    `/bots/${encodeURIComponent(name)}/routines/${encodeURIComponent(routineName)}`,
    "PATCH",
    body,
  );
  const routine = routineFromEnvelope(raw);
  if (routine === null) throw new Error("The server returned an unreadable routine.");
  return routine;
}

/**
 * The schedule line for one routine: the stored label, else a reading of the
 * stored spec, else the raw `schedule_type` — `null` only when the record
 * carried none of them.
 */
export function routineScheduleLine(routine: BotRoutine): string | null {
  if (routine.schedule) return routine.schedule;
  const spec = routine.schedule_spec;
  if (routine.schedule_type === "cron" && typeof spec?.["cron"] === "string")
    return `cron: ${spec["cron"]}`;
  if (typeof spec?.["every_seconds"] === "number") return `every ${spec["every_seconds"]}s`;
  if (typeof spec?.["run_at"] === "string") return `once at ${spec["run_at"]}`;
  return routine.schedule_type;
}

/**
 * The task-retirement sentence rendered after a delete, in the server's own
 * terms. `task_deletion` is passed through verbatim in the fallback so a newer
 * Gateway's word is shown rather than guessed at.
 */
export function deletionNote(result: BotRoutineDeleted): string {
  const name = result.routine ?? "the routine";
  switch (result.task_deletion) {
    case "deleted":
      return `Removed ${name} and retired its scheduled task.`;
    case "not_found":
      return `Removed ${name}. Its scheduled task was already gone — the dangling record is cleaned up.`;
    case "no_task_recorded":
      return `Removed ${name}. No scheduled task was recorded for it.`;
    case "owner_not_recorded":
      return `Removed ${name}. Its task's owner was not recorded, so the task (if any) was left in place.`;
    default:
      return result.task_deletion === null
        ? `Removed ${name}. The Gateway did not report the task's disposal.`
        : `Removed ${name} (task: ${result.task_deletion}).`;
  }
}
