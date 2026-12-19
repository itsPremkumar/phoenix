// lib/sentinel.ts — the Sentinel plane: signals, handoffs, passes and the
// human decisions the engine could not close.
//
// Routes (crates/hosts/phoenix-api-parity-ext/src/autonomy.rs, prefix /api/autonomy):
//   GET  /sentinel/signals                → the signal ledger records
//   GET  /sentinel/reports               → the pass ledger records
//   POST /sentinel/run                   → one pass; returns the pass ledger record
//   GET  /sentinel/analytics             → { signals, by_kind, by_severity, escalations }
//   GET  /sentinel/kinds                 → declared fault kinds + the server's detail
//   GET  /sentinel/escalations           → human handoffs (ledger records)
//   POST /sentinel/escalations/{id}/acknowledge  → admin; marks it seen
//   POST /sentinel/escalations/{id}/resolve      → admin; records the decision
//
// Every list route answers ledger records, not the flat shapes the old Python
// gateway sent:
//
//   { id, collection, state, version, body, created_at, updated_at }
//
// The body is where the run wrote its own fields (kind, severity, subject,
// detail, signals, by_kind, …). Reading those fields off the record's top
// level is how this panel used to render blank ids, "nobody yet" for decided
// handoffs, and 0 for every pass count. The mappers below read `state` and
// `body` together and keep an absent body count absent (`null`), never `0`.
import { get, send, pick, failureText as sharedFailureText } from "./http";

/** The gateway's window for every capped Sentinel read. */
const MAX_ANALYTICS_LIMIT = 200;
const DEFAULT_ANALYTICS_LIMIT = 50;

export type Tone = "green" | "amber" | "gray" | "blue" | "red" | "purple" | "cyan" | "indigo";

/* ── Value narrowing ─────────────────────────────────────────────────────── */

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function records(value: unknown): Array<Record<string, unknown>> {
  return Array.isArray(value) ? value.filter(isRecord) : [];
}

function numOrNull(v: unknown): number | null {
  if (typeof v === "boolean") return null;
  if (typeof v === "number" && Number.isFinite(v) && v >= 0) return v;
  return null;
}

function intOrZero(v: unknown): number {
  const n = numOrNull(v);
  return n === null ? 0 : Math.floor(n);
}

function strOrNull(v: unknown): string | null {
  return typeof v === "string" && v !== "" ? v : null;
}

function countMap(v: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (isRecord(v)) {
    for (const [key, value] of Object.entries(v)) {
      out[key] = intOrZero(value);
    }
  }
  return out;
}

function strList(v: unknown): string[] {
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string" && x !== "") : [];
}

/**
 * The run/decision fields of a ledger record.
 *
 * A list route wraps every row as `{ id, state, body, … }`; the run and
 * decision routes answer the record directly. Reading `body` when present and
 * the record itself otherwise serves both without inventing a second shape.
 */
function recordBody(raw: Record<string, unknown>): Record<string, unknown> {
  return isRecord(raw["body"]) ? raw["body"] : raw;
}

/* ── Analytics ───────────────────────────────────────────────────────────── */

interface SentinelEscalationCounts {
  total: number;
  open: number;
  acknowledged: number;
  resolved: number;
}

/**
 * What GET /sentinel/analytics actually answers: the signal ledger grouped by
 * kind and severity, plus the handoff states. It carries no pass, repair,
 * revert or duration counters — those were fields of the retired Python fold
 * and reading them here only ever produced zeros.
 */
export interface SentinelAnalytics {
  signals: number;
  by_kind: Record<string, number>;
  by_severity: Record<string, number>;
  escalations: SentinelEscalationCounts;
}

function toAnalytics(d: Record<string, unknown>): SentinelAnalytics {
  const escalations = isRecord(d["escalations"]) ? d["escalations"] : {};
  return {
    signals: intOrZero(d["signals"]),
    by_kind: countMap(d["by_kind"]),
    by_severity: countMap(d["by_severity"]),
    escalations: {
      total: intOrZero(escalations["total"]),
      open: intOrZero(escalations["open"]),
      acknowledged: intOrZero(escalations["acknowledged"]),
      resolved: intOrZero(escalations["resolved"]),
    },
  };
}

/** GET /sentinel/analytics — the signal and handoff ledger grouped by the server. */
export async function getSentinelAnalytics(): Promise<SentinelAnalytics> {
  const d = await get<Record<string, unknown>>("/autonomy/sentinel/analytics");
  return toAnalytics(isRecord(d) ? d : {});
}

/* ── Fault kinds ─────────────────────────────────────────────────────────── */

interface SentinelKindEntry {
  kind: string;
  /** The server's own sentence for what this kind means; null when it sent none. */
  detail: string | null;
}

export interface SentinelKinds {
  kinds: SentinelKindEntry[];
}

/**
 * GET /sentinel/kinds — the declared registry, never a scan.
 *
 * The route declares `{kind, detail}` rows. It says nothing about repair
 * registration, so this client carries no `repair_registered` flag: a `false`
 * defaulted from an absent field was rendered as "Repair strategy: none", a
 * claim the server never made.
 */
export async function getSentinelKinds(): Promise<SentinelKinds> {
  const d = (await get<Record<string, unknown>>("/autonomy/sentinel/kinds")) ?? {};
  return {
    kinds: records(d["kinds"]).map((entry) => ({
      kind: String(pick(entry, ["kind"], "")),
      detail: strOrNull(entry["detail"]),
    })),
  };
}

/* ── Human handoffs ──────────────────────────────────────────────────────── */

export interface SentinelEscalation {
  /** The ledger record id (`escalation_…`), the row's real identity. */
  escalation_id: string;
  /** The ledger record state: open, acknowledged or resolved. */
  state: string | null;
  kind: string | null;
  subject: string | null;
  detail: string | null;
  signal_id: string | null;
  report_id: string | null;
  raised_at: string | null;
  created_at: string | null;
  updated_at: string | null;
}

export interface SentinelEscalations {
  escalations: SentinelEscalation[];
  total: number;
  returned: number;
  truncated: boolean;
}

function toEscalation(raw: Record<string, unknown>): SentinelEscalation {
  const body = recordBody(raw);
  return {
    escalation_id: String(pick(raw, ["id", "escalation_id"], "")),
    state: strOrNull(raw["state"]),
    kind: strOrNull(body["kind"]),
    subject: strOrNull(body["subject"]),
    detail: strOrNull(body["detail"]),
    signal_id: strOrNull(body["signal_id"]),
    report_id: strOrNull(body["report_id"]),
    raised_at: strOrNull(body["raised_at"]),
    created_at: strOrNull(raw["created_at"]),
    updated_at: strOrNull(raw["updated_at"]),
  };
}

/** GET /sentinel/escalations?limit=N — the handoff ledger, in store order. */
export async function getSentinelEscalations(
  limit = DEFAULT_ANALYTICS_LIMIT,
  status: string | null = null,
): Promise<SentinelEscalations> {
  const bounded = clampLimit(limit);
  const query = status ? `&status=${encodeURIComponent(status)}` : "";
  const d = (await get<Record<string, unknown>>(`/autonomy/sentinel/escalations?limit=${bounded}${query}`)) ?? {};
  const escalations = records(d["escalations"]).map(toEscalation);
  const returned = numOrNull(d["returned"]);
  const total = numOrNull(d["total"]);
  return {
    escalations,
    total: total === null ? escalations.length : total,
    returned: returned === null ? escalations.length : returned,
    // `truncated` is derived as well as read: a Gateway that bounds the list
    // without declaring it would otherwise look internally consistent.
    truncated: d["truncated"] === true || (returned !== null && total !== null && returned < total),
  };
}

/* ── Passes ──────────────────────────────────────────────────────────────── */

/** One pass ledger record: `state` plus the report the run wrote into `body`. */
export interface SentinelPassReport {
  id: string;
  state: string | null;
  created_at: string | null;
  /** body.finished_at — when the pass itself finished. */
  finished_at: string | null;
  signals: number | null;
  escalations: number | null;
  by_kind: Record<string, number>;
  signal_ids: string[];
  escalation_ids: string[];
  /** body.checked: which sources the pass could actually read. */
  checked: Record<string, boolean>;
}

export interface SentinelReports {
  reports: SentinelPassReport[];
}

function toPassReport(raw: Record<string, unknown>): SentinelPassReport {
  const body = recordBody(raw);
  const checked: Record<string, boolean> = {};
  if (isRecord(body["checked"])) {
    for (const [key, value] of Object.entries(body["checked"])) {
      if (typeof value === "boolean") checked[key] = value;
    }
  }
  return {
    id: String(pick(raw, ["id"], "")),
    state: strOrNull(raw["state"]),
    created_at: strOrNull(raw["created_at"]),
    finished_at: strOrNull(body["finished_at"]),
    signals: numOrNull(body["signals"]),
    escalations: numOrNull(body["escalations"]),
    by_kind: countMap(body["by_kind"]),
    signal_ids: strList(body["signal_ids"]),
    escalation_ids: strList(body["escalation_ids"]),
    checked,
  };
}

/** GET /sentinel/reports?limit=N — the pass ledger in the order the store returned it. */
export async function getSentinelReports(limit = DEFAULT_ANALYTICS_LIMIT): Promise<SentinelReports> {
  const bounded = clampLimit(limit);
  const d = (await get<Record<string, unknown>>(`/autonomy/sentinel/reports?limit=${bounded}`)) ?? {};
  return { reports: records(d["reports"]).map(toPassReport) };
}

/**
 * POST /sentinel/run — one real pass.
 *
 * `auto_heal` is always sent: false = observe-only (default), true = a repair
 * pass. The route answers the created ledger record, so the reading comes from
 * its `body` (`signals`, `escalations`, `by_kind`, `checked`, `finished_at`)
 * instead of the flat RunReport fields the retired Python route sent.
 */
export async function runSentinelPass(autoHeal = false): Promise<SentinelPassReport> {
  const d = await send<Record<string, unknown>>("/autonomy/sentinel/run", "POST", { auto_heal: autoHeal });
  return toPassReport(isRecord(d) ? d : {});
}

/* ── Signals ────────────────────────────────────────────────────────────── */

interface SentinelSignal {
  id: string;
  state: string | null;
  kind: string | null;
  severity: string | null;
  subject: string | null;
  detail: string | null;
  report_id: string | null;
  at: string | null;
}

export interface SentinelSignals {
  count: number;
  signals: SentinelSignal[];
}

/** GET /sentinel/signals — read-only collection; the run route is what acts. */
export async function getSentinelSignals(): Promise<SentinelSignals> {
  const d = (await get<Record<string, unknown>>("/autonomy/sentinel/signals")) ?? {};
  const signals = records(d["signals"]).map((raw) => {
    const body = recordBody(raw);
    return {
      id: String(pick(raw, ["id"], "")),
      state: strOrNull(raw["state"]),
      kind: strOrNull(body["kind"]),
      severity: strOrNull(body["severity"]),
      subject: strOrNull(body["subject"]),
      detail: strOrNull(body["detail"]),
      report_id: strOrNull(body["report_id"]),
      at: strOrNull(body["at"]),
    };
  });
  const count = numOrNull(d["count"]);
  return { count: count === null ? signals.length : count, signals };
}

/* ── Writes ─────────────────────────────────────────────────────────────── */

export interface SentinelEscalationDecision {
  escalation: SentinelEscalation;
  /** True only when the returned record is in the state the verb asked for. */
  applied: boolean;
  note: string | null;
}

/**
 * POST /sentinel/escalations/{id}/acknowledge — mark one handoff as seen.
 * Admin-only; a 403 is the answer, not a failure to retry.
 */
export async function acknowledgeSentinelEscalation(escalationId: string): Promise<SentinelEscalationDecision> {
  return decideEscalation(escalationId, "acknowledge", "acknowledged");
}

/** The server's own bound for a resolution note (`RESOLUTION_NOTE_MAX_CHARS`). */
const MAX_RESOLUTION_NOTE_CHARS = 2000;

/**
 * POST /sentinel/escalations/{id}/resolve — record the human decision.
 * Admin-only; the note is sent with the request, trimmed and bounded the way
 * the server trims and bounds it.
 */
export async function resolveSentinelEscalation(escalationId: string, note = ""): Promise<SentinelEscalationDecision> {
  const trimmed = note.trim();
  // The server counts characters (Unicode scalar values) after trimming.
  // `Array.from` iterates the same unit; `s.length` counts UTF-16 code units
  // and would refuse a note the server accepts (2000 astral code points are
  // 4000 code units).
  if (Array.from(trimmed).length > MAX_RESOLUTION_NOTE_CHARS) {
    throw new Error(`resolution note must be <= ${MAX_RESOLUTION_NOTE_CHARS} characters`);
  }
  return decideEscalation(escalationId, "resolve", "resolved", trimmed);
}

async function decideEscalation(
  escalationId: string,
  verb: "acknowledge" | "resolve",
  expectedState: string,
  note = "",
): Promise<SentinelEscalationDecision> {
  // The note belongs to resolve only; acknowledge carries no body fields.
  const payload: Record<string, unknown> = verb === "resolve" ? { note } : {};
  const d =
    (await send<Record<string, unknown>>(
      `/autonomy/sentinel/escalations/${encodeURIComponent(escalationId)}/${verb}`,
      "POST",
      payload,
    )) ?? {};
  const record = isRecord(d["escalation"]) ? d["escalation"] : d;
  const escalation = toEscalation(record);
  return {
    escalation,
    applied: escalation.state === expectedState,
    note:
      escalation.state === null
        ? null
        : `The store now reports the handoff as ${escalation.state}.`,
  };
}

/**
 * The server's own words for a refusal.
 *
 * `errMsg` paraphrases 401/403/404 on purpose — right for an incidental read,
 * wrong for the answer to a deliberate write. This keeps an `Error` carrying
 * a numeric `status` >= 400 verbatim (even an empty message) and falls back
 * to `errMsg` for anything else.
 */
export function failureText(err: unknown): string {
  return sharedFailureText(err, { verbatimStatus: "http-error" });
}

/* ── Pure view helpers (the panel holds no sentence of its own) ──────────── */

/**
 * Refuse a limit the server would reject, naming the bound instead of sending
 * it. Deliberately NOT the shared `clampLimit` in `./http`: that one
 * soft-clamps, while this window refuses out-of-range input and floors
 * fractional limits.
 */
export function clampLimit(limit: number, max = MAX_ANALYTICS_LIMIT): number {
  if (!Number.isFinite(limit)) return DEFAULT_ANALYTICS_LIMIT;
  const floored = Math.floor(limit);
  if (floored < 1) throw new Error(`limit must be >= 1 (got ${limit})`);
  if (floored > max) throw new Error(`limit must be <= ${max} (got ${limit})`);
  return floored;
}

/** Tone per handoff state. An unreported state is neutral gray, never green. */
export function handoffStateTone(state: string | null): Tone {
  switch (state) {
    case "open":
      return "amber";
    case "acknowledged":
      return "blue";
    case "resolved":
      return "green";
    default:
      return "gray";
  }
}

/** Tone per severity word. An unrecognised word is neutral gray. */
export function severityTone(severity: string | null): Tone {
  switch (severity) {
    case "critical":
      return "red";
    case "high":
      return "amber";
    case "medium":
      return "blue";
    case "low":
      return "gray";
    default:
      return "gray";
  }
}

/** One kind's evidence line: the only number the analytics route gives per kind. */
export function kindEvidenceLine(entry: { kind: string; occurrences: number }): string {
  const name = entry.kind || "unnamed kind";
  return entry.occurrences === 1 ? `${name}: seen once` : `${name}: seen ${entry.occurrences}x`;
}

export interface SentinelHealthView {
  tone: Tone;
  label: string;
  reason: string;
}

/**
 * The panel's headline verdict, derived from the four groups the route sends.
 *
 * Ordered so a word is only ever attached to the counters that earned it: an
 * open handoff outranks severity, severity outranks a clean reading, and an
 * empty ledger is stated as a measurement ("none on record"), never as success.
 */
export function analyticsHealthView(a: SentinelAnalytics): SentinelHealthView {
  const high = (a.by_severity["high"] ?? 0) + (a.by_severity["critical"] ?? 0);
  if (a.escalations.open > 0) {
    return {
      tone: "red",
      label: "handoffs waiting",
      reason: `${a.escalations.open} of ${a.escalations.total} escalation(s) are open, so a human decision is still owed`,
    };
  }
  if (high > 0) {
    return {
      tone: "amber",
      label: "high-severity signals",
      reason: `${high} of ${a.signals} signal(s) were recorded at high or critical severity; no handoff is open`,
    };
  }
  if (a.signals > 0) {
    return {
      tone: "blue",
      label: "nothing open",
      reason: `${a.signals} signal(s) on record and ${a.escalations.total} handoff(s), none open`,
    };
  }
  return {
    tone: "gray",
    label: "no signals on record",
    reason: "the store returned no Sentinel signal and no handoff, so nothing here was measured as broken",
  };
}
