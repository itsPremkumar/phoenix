import { get, pick } from "./http";
import { asRecord } from "./api-envelope";
import type { ProjectConstitution, ProjectDecision, ProjectEvent, ProjectStateDigest } from "./project-inspector";

// Canonical definitions live in `./project-inspector` (the single client for
// the whole per-project surface). This digest is a projection of the same
// routes, so its types are re-exported rather than mirrored. The optional
// fields the digest does not read (project id echo, decision arch version,
// constitution markdown/sha/updated_at) stay absent instead of being invented.
export type { ProjectConstitution, ProjectDecision, ProjectEvent, ProjectStateDigest };

/**
 * The read-only digest of one project, for the Projects view.
 *
 * The Gateway exposes ~22 read-only `GET /projects/{id}/*` routes. This module
 * reads the compact ones — the facts that answer "what is this project, what is
 * it doing, and what is waiting on it" — so the project list can show them
 * without the operator hunting for them on another view. The live control
 * surfaces (war-room, RSI, perpetual, canary, blueprints) stay in the Workforce
 * view; this is a digest, not a second implementation of them.
 *
 * Every section is read independently. One route that 404s on an older Gateway,
 * or fails transiently, must not blank the eight that answered — so a section is
 * either data or the server's own reason, never a silent gap.
 */

export type DetailSection<T> =
  | { status: "ok"; data: T }
  | { status: "error"; error: string };

export interface ProjectPendingWork {
  locks: number;
  lock_requests: number;
  approvals: number;
  checkpoints: number;
  handoffs: number;
}

/** Everything one project answered, plus the reason for anything it did not. */
export interface ProjectDetail {
  state: DetailSection<ProjectStateDigest>;
  decisions: DetailSection<ProjectDecision[]>;
  events: DetailSection<ProjectEvent[]>;
  pending: DetailSection<ProjectPendingWork>;
  constitution: DetailSection<ProjectConstitution>;
  /** True when at least one section failed, so the panel can say so up front. */
  partial: boolean;
}

const enc = (id: string): string => encodeURIComponent(id);

/** A string, or `null` when the field is absent. Never `""` for "unknown". */
const str = (record: Record<string, unknown>, key: string): string | null => {
  const value = record[key];
  return typeof value === "string" ? value : null;
};

/** A count, or `null` when the server did not send a number. Never coerced to 0. */
const count = (record: Record<string, unknown>, key: string): number | null => {
  const value = record[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
};

/**
 * A field that should be a list, defensively.
 *
 * A non-array here means the server sent something this client cannot read, and
 * rendering it as "empty" would claim there is nothing where the truth is
 * unreadable — so the caller gets `[]` only for a genuinely absent value and
 * `pick`-free strictness elsewhere. Kept simple on purpose: every route probed
 * returns either the key as a list or omits it.
 */
const list = (value: unknown): Array<Record<string, unknown>> =>
  Array.isArray(value) ? (value as Array<Record<string, unknown>>) : [];

/**
 * A server collection.
 *
 * The Rust project routes answer `{data:[...]}`; older envelopes named the
 * rows. `data` wins when both exist because that is what the routes emit.
 */
const collected = (value: unknown, legacyKey: string): Array<Record<string, unknown>> => {
  const record = asRecord(value);
  if (!record) return [];
  if (Array.isArray(record["data"])) return list(record["data"]);
  return list(record[legacyKey]);
};

/**
 * The text of a stored constitution.
 *
 * The constitution route answers the stored value verbatim: a string for a
 * plain constitution, an object (usually with a `markdown` key) for the
 * structured one, and `null` when the project has none.
 */
const constitutionText = (value: unknown): string | null => {
  if (value === null || value === undefined) return null;
  if (typeof value === "string") return value;
  const record = asRecord(value);
  if (record && typeof record["markdown"] === "string") return record["markdown"];
  if (record && typeof record["text"] === "string") return record["text"];
  return JSON.stringify(value, null, 2);
};

/**
 * Read one section, converting a rejection into the server's own reason.
 *
 * `errMsg` is applied inside the component, so the raw message is carried here to
 * keep this module free of UI concerns.
 */
async function section<T>(read: () => Promise<T>): Promise<DetailSection<T>> {
  try {
    return { status: "ok", data: await read() };
  } catch (error) {
    return { status: "error", error: error instanceof Error ? error.message : String(error) };
  }
}

export async function fetchProjectStateDigest(projectId: string): Promise<DetailSection<ProjectStateDigest>> {
  return section(async () => {
    const body = await get<unknown>(`/projects/${enc(projectId)}/state`);
    const record = asRecord(body);
    if (!record) throw new Error("The server returned an unreadable project state.");
    return {
      project_id: str(record, "project_id") ?? str(record, "id"),
      goal: str(record, "goal") ?? "",
      phase: str(record, "phase") ?? "",
      state: str(record, "state") ?? "",
      arch_version: str(record, "arch_version") ?? "",
      active_agents: count(record, "active_agents"),
      active_tasks: count(record, "active_tasks"),
      blocked_tasks: count(record, "blocked_tasks"),
      completed_tasks: count(record, "completed_tasks"),
      failed_tasks: count(record, "failed_tasks"),
      goals: count(record, "goals"),
      open_conflicts: count(record, "open_conflicts"),
      pending_approvals: count(record, "pending_approvals"),
      // A risk arrives as a bare string on some paths and as an object on
      // others. `pick` only reads object keys, so passing a string through it
      // yields "" — a real risk rendered as a blank bullet, which is worse than
      // not listing it. Both shapes are read.
      open_risks: (Array.isArray(record["open_risks"]) ? record["open_risks"] : []).map((risk) =>
        typeof risk === "string"
          ? risk
          : String(pick(asRecord(risk) ?? {}, ["description", "title", "risk", "text"], "")),
      ),
      // An absent key is "not reported"; an explicit null is "never verified".
      last_verified: "last_verified" in record ? str(record, "last_verified") : undefined,
      latest_decision: "latest_decision" in record ? str(record, "latest_decision") : undefined,
      updated_at: str(record, "updated_at") ?? "",
    };
  });
}

export async function fetchProjectDecisions(projectId: string): Promise<DetailSection<ProjectDecision[]>> {
  return section(async () => {
    const body = await get<unknown>(`/projects/${enc(projectId)}/decisions`);
    const record = asRecord(body);
    if (!record) throw new Error("The server returned an unreadable decisions list.");
    return collected(record, "decisions").map((row, index) => ({
      id: str(row, "id") ?? str(row, "decision_id") ?? `decision-${index}`,
      title: str(row, "title") ?? "",
      // The row carries the text as `detail`; `body` is the older envelope's name.
      body: str(row, "detail") ?? str(row, "body") ?? "",
      state: str(row, "state") ?? "",
      options: Array.isArray(row["options"])
        ? row["options"].filter((option): option is string => typeof option === "string")
        : [],
      made_by: str(row, "author") ?? str(row, "made_by") ?? "",
      created_at: str(row, "created_at") ?? "",
      decided_at: str(row, "decided_at"),
    }));
  });
}

export async function fetchProjectEvents(projectId: string): Promise<DetailSection<ProjectEvent[]>> {
  return section(async () => {
    const body = await get<unknown>(`/projects/${enc(projectId)}/events`);
    const record = asRecord(body);
    if (!record) throw new Error("The server returned an unreadable event feed.");
    return collected(record, "events")
      .map((row, index) => ({
        id: str(row, "id") ?? str(row, "event_id") ?? `event-${index}`,
        // The row calls it `kind`; `type` is the older envelope's name.
        type: str(row, "kind") ?? str(row, "type") ?? "",
        actor: str(row, "actor") ?? "",
        message: str(row, "message"),
        created_at: str(row, "created_at") ?? "",
        seq: count(row, "seq"),
        payload: asRecord(row["payload"]),
      }))
      // Newest first: the point of an activity feed is what just happened. An
      // unparseable timestamp sorts last rather than first, so a row the server
      // did not date cannot displace a real recent event.
      .sort((a, b) => (b.created_at || "").localeCompare(a.created_at || ""));
  });
}

export async function fetchProjectPendingWork(projectId: string): Promise<DetailSection<ProjectPendingWork>> {
  return section(async () => {
    const base = `/projects/${enc(projectId)}`;
    // Counts only, and deliberately NOT /decisions: `fetchProjectDecisions()`
    // already reads that route in full, and the aggregate derives the decision
    // count from it. Reading it here too meant two identical requests per
    // project render, and the two answers could disagree.
    //
    // Lock requests are their own route: `/locks` lists held locks only.
    const [locks, lockRequests, approvals, checkpoints, handoffs] = await Promise.allSettled([
      get<unknown>(`${base}/locks`),
      get<unknown>(`${base}/lock-requests`),
      get<unknown>(`${base}/approvals`),
      get<unknown>(`${base}/checkpoints`),
      get<unknown>(`${base}/handoffs`),
    ]);
    const settled = [locks, lockRequests, approvals, checkpoints, handoffs];
    const rejected = settled.find((r) => r.status === "rejected");
    if (rejected?.status === "rejected") {
      throw rejected.reason instanceof Error ? rejected.reason : new Error(String(rejected.reason));
    }
    const value = (result: PromiseSettledResult<unknown>): unknown =>
      result.status === "fulfilled" ? result.value : undefined;
    return {
      locks: collected(value(locks), "locks").length,
      lock_requests: collected(value(lockRequests), "pending_requests").length,
      approvals: collected(value(approvals), "approvals").length,
      checkpoints: collected(value(checkpoints), "checkpoints").length,
      handoffs: collected(value(handoffs), "handoffs").length,
    };
  });
}

export async function fetchProjectConstitution(projectId: string): Promise<DetailSection<ProjectConstitution>> {
  return section(async () => {
    const body = await get<unknown>(`/projects/${enc(projectId)}/constitution`);
    const record = asRecord(body);
    if (!record) throw new Error("The server returned an unreadable constitution.");
    const stored = record["constitution"];
    const markdown = constitutionText(stored);
    return {
      // The route answers with the stored constitution itself; an explicit
      // `present` flag is only read from an older envelope that had no value.
      present:
        stored === undefined
          ? typeof record["present"] === "boolean"
            ? record["present"]
            : null
          : markdown !== null && markdown.length > 0,
      markdown,
      template: str(record, "template") ?? "",
    };
  });
}

/**
 * Read every section at once, in parallel.
 *
 * Returns partial reads rather than rejecting: the caller renders what arrived
 * and states plainly what did not.
 */
export async function fetchProjectDetail(projectId: string): Promise<ProjectDetail> {
  const [state, decisions, events, pending, constitution] = await Promise.all([
    fetchProjectStateDigest(projectId),
    fetchProjectDecisions(projectId),
    fetchProjectEvents(projectId),
    fetchProjectPendingWork(projectId),
    fetchProjectConstitution(projectId),
  ]);
  const sections = [state, decisions, events, pending, constitution];
  return {
    state,
    decisions,
    events,
    pending,
    constitution,
    partial: sections.some((s) => s.status === "error"),
  };
}
