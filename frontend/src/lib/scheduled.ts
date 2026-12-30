import { text } from "./api-envelope";
import { asList, get, pick, send } from "./http";

export interface ScheduledTask {
  id: string;
  title: string;
  prompt: string;
  schedule_type: string;
  schedule_spec: Record<string, unknown>;
  /** The server's own display string for the schedule (`schedule`). */
  schedule_label?: string;
  timezone: string;
  status: string;
  last_status?: string;
  assistant_id?: string;
  next_run?: string;
}

/**
 * The schedule in the shape `describeSchedule` reads.
 *
 * `GET /scheduled-tasks` answers `schedule_kind` plus one of `schedule_cron` /
 * `schedule_interval_seconds` (and a display `schedule`); older callers still
 * send `schedule_type` + `schedule_spec`. Prefer the explicit spec, then the
 * fields the route sends, and leave the object empty when nothing was sent so
 * the description falls back to the server's display string rather than
 * claiming "manual".
 */
function scheduleSpecOf(t: Record<string, unknown>): Record<string, unknown> {
  const explicit = t["schedule_spec"];
  if (
    explicit &&
    typeof explicit === "object" &&
    !Array.isArray(explicit) &&
    Object.keys(explicit).length > 0
  ) {
    return explicit as Record<string, unknown>;
  }
  // Legacy rows store the parsed cron object here; that is not an expression.
  const cron =
    typeof t["schedule_cron"] === "string" &&
    t["schedule_cron"].trim() &&
    !t["schedule_cron"].trim().startsWith("{")
      ? t["schedule_cron"]
      : null;
  if (cron) return { cron };
  if (typeof t["schedule_interval_seconds"] === "number")
    return { every_seconds: t["schedule_interval_seconds"] };
  return {};
}

function toTask(t: Record<string, unknown>): ScheduledTask {
  return {
    id: String(pick(t, ["id", "task_id"], "")),
    title: String(pick(t, ["title", "name"], "")),
    prompt: String(pick(t, ["prompt", "input"], "")),
    schedule_type: String(pick(t, ["schedule_type", "schedule_kind"], "")),
    schedule_spec: scheduleSpecOf(t),
    ...(typeof t["schedule"] === "string" && t["schedule"].trim()
      ? { schedule_label: t["schedule"] }
      : {}),
    timezone: String(pick(t, ["timezone"], "")),
    status: String(pick(t, ["status", "state"], "unknown")),
    ...(typeof t["last_status"] === "string" ? { last_status: t["last_status"] } : {}),
    ...(typeof t["assistant_id"] === "string" ? { assistant_id: t["assistant_id"] } : {}),
    ...(typeof t["next_run_at"] === "string"
      ? { next_run: t["next_run_at"] }
      : typeof t["next_run"] === "string"
        ? { next_run: t["next_run"] }
        : {}),
  };
}

export async function listScheduledTasks(): Promise<ScheduledTask[]> {
  const d = await get<unknown>("/scheduled-tasks");
  return asList(d, ["tasks", "data"]).map((t) => toTask(t));
}

export interface TaskDraft {
  title: string;
  prompt: string;
  schedule_type: "cron" | "interval";
  cron?: string;
  interval_seconds?: number;
  timezone: string;
  assistant_id?: string;
}

export async function createScheduledTask(draft: TaskDraft): Promise<ScheduledTask> {
  const body: Record<string, unknown> = {
    title: draft.title,
    prompt: draft.prompt,
    schedule_type: draft.schedule_type,
    schedule_spec:
      draft.schedule_type === "cron"
        ? { cron: draft.cron }
        : { every_seconds: draft.interval_seconds },
    timezone: draft.timezone,
  };
  if (draft.assistant_id) body["assistant_id"] = draft.assistant_id;
  const d = await send<Record<string, unknown>>("/scheduled-tasks", "POST", body);
  return toTask(d);
}

export async function pauseTask(id: string): Promise<void> {
  await send(`/scheduled-tasks/${encodeURIComponent(id)}/pause`, "POST", {});
}

export async function resumeTask(id: string): Promise<void> {
  await send(`/scheduled-tasks/${encodeURIComponent(id)}/resume`, "POST", {});
}

export async function triggerTask(id: string): Promise<void> {
  await send(`/scheduled-tasks/${encodeURIComponent(id)}/trigger`, "POST", {});
}

export async function deleteTask(id: string): Promise<void> {
  await send(`/scheduled-tasks/${encodeURIComponent(id)}`, "DELETE");
}

export async function taskRuns(id: string): Promise<Array<Record<string, unknown>>> {
  const d = await get<unknown>(`/scheduled-tasks/${encodeURIComponent(id)}/runs`);
  return asList(d, ["runs", "data"]);
}

export async function previewCron(cron: string, timezone: string): Promise<string[]> {
  const d = await send<Record<string, unknown>>("/scheduled-tasks/preview-cron", "POST", {
    expression: cron,
    timezone,
    count: 5,
  });
  const occ = d["upcoming"] ?? d["occurrences"];
  if (!Array.isArray(occ)) return [];
  return occ.map((o) => {
    if (typeof o === "string") return o;
    const rec = o as Record<string, unknown>;
    return text(rec["local_time"] ?? rec["run_at"] ?? JSON.stringify(o));
  });
}

/** Friendly one-line summary of a task's schedule. */
export function describeSchedule(t: ScheduledTask): string {
  const spec = t.schedule_spec || {};
  if (t.schedule_type === "cron" && typeof spec["cron"] === "string")
    return `Cron: ${spec["cron"]}`;
  if (typeof spec["every_seconds"] === "number") return `Every ${spec["every_seconds"]}s`;
  // The server's display string is still the schedule it stored; only fall
  // back to the bare kind when it sent neither.
  if (t.schedule_label)
    return t.schedule_type === "cron" ? `Cron: ${t.schedule_label}` : t.schedule_label;
  return t.schedule_type || "manual";
}
