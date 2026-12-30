import type { BotProfile, BotSmokeOutcome, BotTemplate, FleetHealth } from "@/types/bots";
import { apiFetch } from "./api-client";
import { text } from "./api-envelope";

/**
 * Map the recorded smoke outcome, or `null` when none is recorded.
 *
 * `status` is the one field that must be present for the outcome to mean
 * anything; a malformed blob is treated as "no recorded smoke" rather than a
 * partial verdict. Every other field degrades to `null` individually — absent
 * is null, never `""` / `0` / `false` (the honesty contract in
 * `lib/bot-detail.ts`).
 */
function normalizeSmoke(raw: unknown): BotSmokeOutcome | null {
  if (!raw || typeof raw !== "object") return null;
  const s = raw as Record<string, unknown>;
  if (typeof s["status"] !== "string" || !s["status"]) return null;
  return {
    status: s["status"],
    run_id: typeof s["run_id"] === "string" ? s["run_id"] : null,
    thread_id: typeof s["thread_id"] === "string" ? s["thread_id"] : null,
    observed_status: typeof s["observed_status"] === "string" ? s["observed_status"] : null,
    answered: s["answered"] === true,
    detail: typeof s["detail"] === "string" ? s["detail"] : null,
    at: typeof s["at"] === "string" ? s["at"] : null,
  };
}

function parseStringList(val: unknown): string[] {
  if (Array.isArray(val)) return val.map(String);
  if (typeof val === "string" && val.trim()) {
    try {
      const parsed = JSON.parse(val);
      if (Array.isArray(parsed)) return parsed.map(String);
    } catch {
      return val
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
    }
  }
  return [];
}

/** Map one raw `GET /api/bots` row onto a BotProfile (exported for tests). */
export function normalizeBot(raw: Record<string, unknown>): BotProfile {
  const source =
    raw["data"] && typeof raw["data"] === "object" && !Array.isArray(raw["data"])
      ? (raw["data"] as Record<string, unknown>)
      : raw;
  const taskStats = (source["task_stats"] as BotProfile["task_stats"]) || {};
  const statusStr =
    typeof source["status"] === "string" && source["status"]
      ? source["status"]
      : typeof source["state"] === "string" && source["state"]
        ? source["state"]
        : null;
  const isAlive =
    source["alive"] === true ||
    statusStr === "active" ||
    source["state"] === "active" ||
    source["dispatchable"] === true;
  // Activity is a requested projection. Absent stays null: rendering an
  // unrequested row as "0 unread" would claim the server measured zero rather
  // than that nobody asked. The live routes name the counter
  // `unread_messages` - on the profile row, or beside `data` in the single-bot
  // envelope - while `unread_count` is the older name, kept first.
  const unreadCount =
    typeof source["unread_count"] === "number"
      ? source["unread_count"]
      : typeof source["unread_messages"] === "number"
        ? source["unread_messages"]
        : typeof raw["unread_messages"] === "number"
          ? raw["unread_messages"]
          : null;
  return {
    name: text(source["name"]) || "unknown",
    display_name: text(source["display_name"]) || text(source["name"]) || "Unknown",
    role: text(source["role"]) || "Specialist Agent",
    soul: typeof source["soul"] === "string" ? source["soul"] : "",
    model: typeof source["model"] === "string" ? source["model"] : undefined,
    toolsets: parseStringList(source["toolsets"]),
    skills: parseStringList(source["skills"]),
    avatar: typeof source["avatar"] === "string" ? source["avatar"] : "",
    status: statusStr,
    last_active:
      typeof source["last_active"] === "string"
        ? source["last_active"]
        : typeof source["updated_at"] === "string"
          ? source["updated_at"]
          : null,
    version: typeof source["version"] === "number" ? source["version"] : 1,
    epoch: typeof source["epoch"] === "string" ? source["epoch"] : null,
    department: typeof source["department"] === "string" ? source["department"] : "engineering",
    reports_to: typeof source["reports_to"] === "string" ? source["reports_to"] : null,
    responsibilities: parseStringList(source["responsibilities"]),
    capabilities: parseStringList(source["capabilities"]),
    heartbeat:
      typeof source["heartbeat"] === "string"
        ? source["heartbeat"]
        : typeof source["last_heartbeat_at"] === "string"
          ? source["last_heartbeat_at"]
          : null,
    succession_fallback:
      typeof source["succession_fallback"] === "string" ? source["succession_fallback"] : null,
    // Backend returns null for bots with no recorded runs (unverified).
    // Never coerce null → 1 — that would fabricate a perfect score.
    reputation_score:
      typeof source["reputation_score"] === "number" ? source["reputation_score"] : null,
    task_stats: taskStats,
    routines: Array.isArray(source["routines"])
      ? (source["routines"] as Array<Record<string, unknown>>)
      : [],
    created_at: typeof source["created_at"] === "string" ? source["created_at"] : null,
    updated_at: typeof source["updated_at"] === "string" ? source["updated_at"] : null,
    unread_count: unreadCount,
    last_message_preview:
      typeof source["last_message_preview"] === "string" ? source["last_message_preview"] : null,
    last_message_at:
      typeof source["last_message_at"] === "number" ? source["last_message_at"] : null,
    last_message_sender:
      typeof source["last_message_sender"] === "string" ? source["last_message_sender"] : null,
    last_message_withheld: source["last_message_withheld"] === true,
    // No recorded smoke => "created · unverified". The badge may not infer a
    // verdict the server did not record.
    smoke: normalizeSmoke(source["smoke"]),
    alive: isAlive,
  };
}

/**
 * The roster read itself (`GET /api/bots`), normalized.
 *
 * Failures propagate: transport errors from `apiFetch`, and an unreadable
 * body from `res.json`. `fetchBots` presents them as a rejection;
 * `fetchBotsResult` keeps them as data.
 */
async function readBots(params?: {
  status?: string;
  department?: string;
  activity?: boolean;
}): Promise<BotProfile[]> {
  const qs = new URLSearchParams();
  if (params?.status) qs.set("status", params.status);
  if (params?.department) qs.set("department", params.department);
  // `activity` is accepted for callers but deliberately NOT sent: GET
  // /api/bots has no activity projection (workforce.rs ListBotsQuery reads
  // only status, department and limit), so the parameter was silently
  // ignored and the activity fields never arrived. They stay null below -
  // "not reported" - instead of being inferred from a payload that does not
  // carry them. Re-enable the opt-in only when the route implements it.
  const suffix = qs.toString() ? `?${qs.toString()}` : "";
  const res = await apiFetch(`/bots${suffix}`);
  const data = await res.json();
  const list = Array.isArray(data.bots)
    ? data.bots
    : Array.isArray(data.data)
      ? data.data
      : Array.isArray(data)
        ? data
        : [];
  return list.map((b: Record<string, unknown>) => normalizeBot(b));
}

/**
 * The roster, rejecting on a failed read.
 *
 * `[]` is the server's claim "there are no bots", so it may only come from a
 * read that succeeded. An unreachable backend rejects with its reason (the
 * caller's empty state is then an error state, not an empty fleet). Surfaces
 * that must show the failure inline use `fetchBotsResult` instead.
 */
export async function fetchBots(params?: {
  status?: string;
  department?: string;
  activity?: boolean;
}): Promise<BotProfile[]> {
  return readBots(params);
}

/**
 * The roster read, keeping "the server said there is nothing" apart from
 * "the read failed".
 *
 * `fetchBots` rejects on failure, which is right for a caller that can show
 * an error state and wrong for one that only has an empty grid: it would
 * paint a failed read as an empty fleet. This returns the same `FetchResult`
 * shape `api.ts::fetchThreadsResult` established, so a surface that must
 * disclose a degraded read has one vocabulary for it.
 */
export async function fetchBotsResult(params?: {
  status?: string;
  department?: string;
  activity?: boolean;
}): Promise<{ ok: true; value: BotProfile[] } | { ok: false; error: string }> {
  try {
    return { ok: true, value: await readBots(params) };
  } catch (err) {
    const error = err instanceof Error ? err.message : String(err);
    console.error("Failed to fetch bots:", err);
    return { ok: false, error };
  }
}

/**
 * Is this failure the Gateway's "no such bot" (HTTP 404)?
 *
 * The transport's failure type carries the public `kind`/`status` fields;
 * reading those keeps the answer right for any error shaped that way.
 */
function isNotFound(err: unknown): boolean {
  return (
    typeof err === "object" &&
    err !== null &&
    "kind" in err &&
    err.kind === "http" &&
    "status" in err &&
    err.status === 404
  );
}

/**
 * One bot's profile (`GET /api/bots/{name}`).
 *
 * `null` means exactly "the registry does not know this name" (a 404). Every
 * other failure - the store down, offline, a 403 - rejects with its reason:
 * a caller cannot tell a swallowed failure from a missing bot, and must not
 * render one as the other.
 */
export async function fetchBot(name: string): Promise<BotProfile | null> {
  try {
    const res = await apiFetch(`/bots/${encodeURIComponent(name)}`);
    return normalizeBot(await res.json());
  } catch (err) {
    if (isNotFound(err)) return null;
    throw err;
  }
}

/**
 * The role-template catalog (`GET /api/bots/templates`).
 *
 * The live route answers `{templates: [{slug, display, role, avatar,
 * department, reports_to, responsibilities, capabilities}]}` — the handle is
 * `slug` (alpha/bots/templates.py `list_templates`). This projection used to
 * cast the array straight to `BotTemplate`, which reads `name`, so every row
 * would have arrived with an undefined handle the moment anything consumed it.
 *
 * Rejects on failure: `[]` must mean the server listed no templates, not that
 * the read failed (frontend/src/AGENTS.md → Client honesty rules).
 */
export interface BotRosterRow {
  id: string;
  name: string;
  display_name: string | null;
  role: string;
  department: string;
  state: string;
  last_heartbeat_at: string | null;
  last_message?: { from: string; snippet: string; at: string } | null;
  unread: number;
}

/**
 * The fleet as a roster: one cheap read with each bot's latest inbox message
 * and unread count — the data behind roster previews and badges.
 */
export async function fetchBotRoster(): Promise<BotRosterRow[]> {
  const res = await apiFetch(`/bots/roster`);
  const data = (await res.json()) as { bots?: BotRosterRow[] };
  return Array.isArray(data.bots) ? data.bots : [];
}

export async function fetchBotTemplates(): Promise<BotTemplate[]> {
  const res = await apiFetch(`/bots/templates`);
  const data = await res.json();
  const raw = data.templates ?? data.data;
  const list: Array<Record<string, unknown>> = Array.isArray(raw)
    ? raw
    : raw && typeof raw === "object"
      ? Object.entries(raw as Record<string, unknown>).map(([name, t]) => ({
          ...(t && typeof t === "object" ? (t as Record<string, unknown>) : {}),
          slug: name,
        }))
      : [];
  return list
    .map((t) => ({
      name: text(t["slug"] ?? t["name"]),
      display: text(t["display"]),
      role: text(t["role"]),
      avatar: text(t["avatar"]),
      department: text(t["department"]),
      reports_to: typeof t["reports_to"] === "string" ? t["reports_to"] : null,
      responsibilities: Array.isArray(t["responsibilities"])
        ? (t["responsibilities"] as string[])
        : [],
      capabilities: Array.isArray(t["capabilities"]) ? (t["capabilities"] as string[]) : [],
    }))
    .filter((t) => t.name !== "");
}

export async function fetchDepartments(): Promise<string[]> {
  try {
    const res = await apiFetch(`/bots/departments`);
    const data = await res.json();
    // The route returns {data:[{department,bots}]}; older builds used
    // {departments:[...]}. Accept both shapes.
    if (Array.isArray(data.departments)) return data.departments;
    const rows = Array.isArray(data.data) ? data.data : [];
    return rows
      .map((row: Record<string, unknown>) => row?.["department"])
      .filter((d: unknown): d is string => typeof d === "string" && d.length > 0);
  } catch (err) {
    console.error("Failed to fetch departments:", err);
    return [];
  }
}

/**
 * One measured counter, or null when the server did not report it.
 *
 * The `|| 0` this replaces was the bug: it could not distinguish "the server
 * measured zero" from "the server sent no such field" (and, because the field
 * name was wrong, the second case was the only one that ever occurred). A
 * non-finite value is also treated as unmeasured rather than summed in as NaN.
 */
function measuredCount(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** Measured runs for one bot, or null when the Gateway reported no counter. */
export function totalRuns(bot: Pick<BotProfile, "task_stats">): number | null {
  return measuredCount(bot.task_stats?.total_runs);
}

/** Measured successful runs for one bot, or null when unreported. */
export function completedRuns(bot: Pick<BotProfile, "task_stats">): number | null {
  return measuredCount(bot.task_stats?.completed);
}

/** Measured failed runs for one bot, or null when unreported. */
export function failedRuns(bot: Pick<BotProfile, "task_stats">): number | null {
  return measuredCount(bot.task_stats?.failed);
}

export function computeFleetHealth(bots: BotProfile[]): FleetHealth {
  const total = bots.length;
  const active = bots.filter((b) => b.status === "active").length;
  const paused = bots.filter((b) => b.status === "paused").length;
  const disabled = bots.filter((b) => b.status === "disabled").length;
  // Average ONLY measured (non-null) scores. Unverified bots must not drag
  // the average to 0, and with nothing measured the honest answer is null —
  // never a fabricated fleet reputation number.
  const measured = bots
    .map((b) => b.reputation_score)
    .filter((s): s is number => typeof s === "number");
  const avg_reputation =
    measured.length === 0 ? null : measured.reduce((sum, s) => sum + s, 0) / measured.length;
  // Every bot must have reported a counter for the sum to mean anything.
  // Averaging `avg_reputation` above may safely exclude unmeasured bots (each
  // one is a disclosed exclusion), but a SUM cannot: dropping a bot that did
  // not answer lowers the total without saying so, so a fleet that ran 3 of 5
  // bots' work would read as "3 tasks done". A partial sum is worse than no
  // number, because it looks complete. null = the fleet total is not measurable.
  const runCounts = bots.map(totalRuns);
  const total_tasks =
    runCounts.length > 0 && runCounts.every((n): n is number => n !== null)
      ? runCounts.reduce((sum, n) => sum + n, 0)
      : null;
  return { total, active, paused, disabled, avg_reputation, total_tasks };
}

export function uniqueDepartments(bots: BotProfile[]): string[] {
  return Array.from(new Set(bots.map((b) => b.department || "general"))).sort();
}

/** What the roster's unread counts can honestly say as a team total. */
export interface UnreadSummary {
  /** The sum over the bots that reported a count. */
  total: number;
  /** How many bots reported one. */
  reported: number;
  /** How many did not - while this is non-zero, `total` is a lower bound. */
  unreported: number;
}

/**
 * Sum the unread counts the roster actually reported.
 *
 * Activity is a requested projection, so a bot whose `unread_count` is null was
 * not asked (or could not answer) - that is not "0 unread". Summing with `?? 0`
 * printed a team total that silently omitted those bots; the count of
 * unreported rows travels with the sum so the line can disclose it.
 */
export function summarizeUnread(bots: Array<Pick<BotProfile, "unread_count">>): UnreadSummary {
  let total = 0;
  let reported = 0;
  for (const bot of bots) {
    const count = measuredCount(bot.unread_count);
    if (count === null) continue;
    total += count;
    reported += 1;
  }
  return { total, reported, unreported: bots.length - reported };
}

/**
 * The one sentence the roster strip may print for those counts.
 *
 * `null` when nothing is unread - an idle badge is noise. When some bots did
 * not report, the total is labelled as the partial sum it is instead of
 * reading as the whole team's.
 */
export function unreadSummaryLine(summary: UnreadSummary): string | null {
  if (summary.total <= 0) return null;
  if (summary.unreported === 0) return `${summary.total} unread across the team`;
  return `${summary.total} unread across ${summary.reported} bot${
    summary.reported === 1 ? "" : "s"
  } · ${summary.unreported} did not report a count`;
}

/** Tell the server this bot was invoked in a run (updates last_active/version). Best-effort. */
export async function touchBot(name: string): Promise<void> {
  try {
    await apiFetch(`/bots/${encodeURIComponent(name)}/match`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: "{}",
    });
  } catch {
    /* offline or not permitted — never block chatting */
  }
}

/** What the create dialog collects; everything but `name` is optional. */
export interface BotCreateInput {
  name: string;
  role?: string;
  /** Template slug from `fetchBotTemplates` — the server resolves the rest. */
  template?: string;
  displayName?: string;
  department?: string;
  /** Must be declared in `config.yaml` models[]; the forge refuses the rest. */
  model?: string;
  skills?: string[];
}

/**
 * The forge's answer (`POST /api/bots`), carrying every honesty field.
 *
 * `alive` is load-bearing: it is true ONLY when the forge ran a smoke probe
 * and that probe answered. A clean build with no probe is `ok: true` with
 * `alive: false` and `smokeTested: false` — "created · unverified", never
 * "alive". `reason`, `steps` and `rollbackReport` are what a refusal carries —
 * including a clean rollback, which is the difference between "nothing was
 * built" and "something half-built is hiding on the roster".
 */
export interface BotForgeResult {
  ok: boolean;
  name: string;
  reason: string;
  alive: boolean;
  smokeTested: boolean;
  rolledBack: boolean;
  steps: string[];
  warnings: string[];
  rollbackReport: string[];
  elapsedSeconds: number;
  /** The forge's own operator-facing message (includes any "heads up" notes). */
  reply: string;
}

/**
 * Forge one bot through the transactional create (`POST /api/bots`).
 *
 * The route answers 200 with `ok: false` for a forge REFUSAL (name taken,
 * unknown template, overlapping role, unconfigured model) because the refusal
 * carries the steps and rollback report; a non-2xx here is a transport or
 * permission failure and rejects with the server's own text.
 */
export async function forgeBot(input: BotCreateInput): Promise<BotForgeResult> {
  const res = await apiFetch(`/bots`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      name: input.name,
      role: input.role ?? "",
      ...(input.template ? { template: input.template } : {}),
      ...(input.displayName ? { display_name: input.displayName } : {}),
      ...(input.department ? { department: input.department } : {}),
      ...(input.model ? { model: input.model } : {}),
      ...(input.skills && input.skills.length > 0 ? { skills: input.skills } : {}),
    }),
  });
  const data = (await res.json()) as Record<string, unknown>;
  return {
    ok: data["ok"] === true,
    name: text(data["name"], input.name),
    reason: text(data["reason"]),
    alive: data["alive"] === true,
    smokeTested: data["smoke_tested"] === true,
    rolledBack: data["rolled_back"] === true,
    steps: Array.isArray(data["steps"]) ? (data["steps"] as string[]) : [],
    warnings: Array.isArray(data["warnings"]) ? (data["warnings"] as string[]) : [],
    rollbackReport: Array.isArray(data["rollback_report"])
      ? (data["rollback_report"] as string[])
      : [],
    elapsedSeconds: typeof data["elapsed_seconds"] === "number" ? data["elapsed_seconds"] : 0,
    reply: text(data["reply"]),
  };
}

/**
 * PATCH a bot profile with only the keys that changed.
 *
 * The response is mapped back through `normalizeBot`, so the caller shows the
 * SERVER's answer after a save rather than the draft the user typed. That is the
 * same rule the project settings form follows: a 2xx means the request was
 * accepted, not proof the registry now reads the way the form claims.
 *
 * Throws with the server's reason. An empty patch is a 422, so this refuses one
 * outright rather than relying on every caller to remember.
 */
export async function updateBotProfile(
  name: string,
  patch: Record<string, unknown>,
): Promise<BotProfile | null> {
  if (Object.keys(patch).length === 0) {
    throw new Error("Refusing to send an empty update: the Gateway rejects it as invalid.");
  }
  const res = await apiFetch(`/bots/${encodeURIComponent(name)}`, {
    method: "PATCH",
    body: JSON.stringify(patch),
  });
  const body = (await res.json()) as Record<string, unknown>;
  // Tolerate a bare profile or one wrapped under `bot` / `profile`.
  const candidate = (body["bot"] ?? body["profile"] ?? body) as Record<string, unknown>;
  if (!candidate || typeof candidate !== "object" || !("name" in candidate)) return null;
  return normalizeBot(candidate);
}

/**
 * DELETE one bot outright (`DELETE /api/bots/{name}`).
 *
 * Unlike archive, which keeps the profile for history, delete removes the
 * profile row, its model config, and its routines. Throws with the server's
 * reason on a non-2xx (404 unknown bot, 403 without the permission).
 */
export async function deleteBot(name: string): Promise<boolean> {
  const res = await apiFetch(`/bots/${encodeURIComponent(name)}`, { method: "DELETE" });
  if (!res.ok) {
    let detail = `HTTP ${res.status}`;
    try {
      const body = (await res.json()) as Record<string, unknown>;
      detail = text(body["detail"] ?? body["error"], detail);
    } catch {
      // keep the status-only reason
    }
    throw new Error(detail);
  }
  const body = (await res.json().catch(() => ({}))) as Record<string, unknown>;
  return body["deleted"] === true;
}

/** The archive route's answer: the archived profile, unwrapped from its envelope. */
export interface BotArchiveResult {
  /** Always true: an unconfirmed archive rejects instead of returning. */
  archived: true;
  /** The profile the server archived, or null when the answer carried none. */
  bot: BotProfile | null;
}

/**
 * Archive one bot (`POST /api/bots/{name}/archive`).
 *
 * Archive is additive beside the hard delete: the profile, its history and its
 * routines stay readable, and the bot's state becomes `archived`. The route
 * answers `{archived: true, data: {...profile}}`; a 200 without that exact
 * confirmation is NOT an archive, so this rejects rather than painting one.
 * A non-2xx (404 unknown bot, 403 without the permission) propagates with the
 * server's own detail through `apiFetch`.
 */
export async function archiveBot(name: string, reason?: string): Promise<BotArchiveResult> {
  const trimmed = reason?.trim();
  const res = await apiFetch(`/bots/${encodeURIComponent(name)}/archive`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(trimmed ? { reason: trimmed } : {}),
  });
  const body = (await res.json().catch(() => null)) as Record<string, unknown> | null;
  if (body?.["archived"] !== true) {
    throw new Error("The server did not confirm the bot archive.");
  }
  // Tolerate the profile under `data` (the live shape), `bot`, or bare. The
  // normalizer already unwraps one further `data` level, so older envelopes
  // map without a second shape branch here.
  const candidate = body["bot"] ?? body["data"] ?? body;
  const bot =
    candidate && typeof candidate === "object" && !Array.isArray(candidate)
      ? normalizeBot(candidate as Record<string, unknown>)
      : null;
  return { archived: true, bot };
}

/**
 * The smoke route's answer (`POST /api/bots/{name}/smoke`).
 *
 * The route ran one REAL bot-scoped run and observed it to terminal. `ok`
 * answers "was a terminal result observed" — a probe that ran and failed is
 * still `ok: true`, with the failure recorded. `alive` is true only when that
 * observed result was success. A non-2xx (403 non-admin, 404 unknown bot, 409
 * busy thread) rejects with the server's own text and is never painted as a
 * smoke result.
 */
export interface BotSmokeResult {
  ok: boolean;
  name: string;
  alive: boolean;
  smoke: BotSmokeOutcome | null;
  runId: string | null;
  reply: string | null;
  messageCount: number | null;
}

/** Run one real bot-scoped smoke probe and return the observed result. */
export async function runBotSmoke(name: string): Promise<BotSmokeResult> {
  const res = await apiFetch(`/bots/${encodeURIComponent(name)}/smoke`, { method: "POST" });
  const data = (await res.json()) as Record<string, unknown>;
  return {
    ok: data["ok"] === true,
    name: text(data["name"], name),
    alive: data["alive"] === true,
    smoke: normalizeSmoke(data["smoke"]),
    runId: typeof data["run_id"] === "string" ? data["run_id"] : null,
    reply: typeof data["reply"] === "string" ? data["reply"] : null,
    messageCount: typeof data["message_count"] === "number" ? data["message_count"] : null,
  };
}

/** The badge state vocabulary: what a bot's record can say about verification. */
export type BotSmokeBadgeState = "unverified" | "passed" | "failed" | "timeout" | "unknown";

/** The badge view-model for one bot, computed once so tests can pin the words. */
export interface BotSmokeBadgeView {
  state: BotSmokeBadgeState;
  label: string;
  /** The smoke run id, shown beside a verdict. Never invented. */
  runId: string | null;
  /** The recorded failure reason, for the badge's `title`. */
  detail: string | null;
}

/**
 * The verification badge for one bot, exactly as the roster records it.
 *
 * Vocabulary is fixed by the plan: **`created · unverified`** (no smoke
 * recorded) → **`smoke passed`** (with the run id). A failed or timed-out
 * probe keeps its own label — neither can borrow "passed", and none of them
 * may render as "alive". A profile that failed to load is "verification
 * unknown", which is NOT the same claim as "created · unverified": the read
 * failed, so nothing is known about this bot at all.
 */
export function botSmokeBadge(bot: Pick<BotProfile, "smoke"> | null): BotSmokeBadgeView {
  if (!bot) {
    return {
      state: "unknown",
      label: "verification unknown — profile read failed",
      runId: null,
      detail: null,
    };
  }
  const smoke = bot.smoke ?? null;
  if (!smoke)
    return { state: "unverified", label: "created · unverified", runId: null, detail: null };
  if (smoke.status === "passed")
    return { state: "passed", label: "smoke passed", runId: smoke.run_id, detail: smoke.detail };
  if (smoke.status === "failed")
    return { state: "failed", label: "smoke failed", runId: smoke.run_id, detail: smoke.detail };
  if (smoke.status === "timeout")
    return {
      state: "timeout",
      label: "smoke timed out",
      runId: smoke.run_id,
      detail: smoke.detail,
    };
  // A verdict this build does not know is shown verbatim — never snapped to a
  // label this build picked.
  return {
    state: "unknown",
    label: `smoke ${smoke.status}`,
    runId: smoke.run_id,
    detail: smoke.detail,
  };
}
