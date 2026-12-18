// lib/supervisor.ts — real-API client for the autonomy plane.
//
// Routers (crates/hosts/phoenix-api-parity-ext/src/autonomy.rs, prefix /api/autonomy):
//   GET  /autonomy/status           → sentinel state + last run + signal/escalation counts
//   GET  /autonomy/sentinel/reports → capability-ledger records of completed passes
//   POST /autonomy/sentinel/run     → one real Sentinel pass; returns the report record
//   GET  /autonomy/sentinel/signals → capability-ledger records of persisted signals
//
// Honesty contract:
//   * The status route sends no supervisor block, no request-time config and no
//     notes. Those fields are not modelled here: reading them as absent objects
//     rendered "supervisor disabled" / "config unavailable" as if measured.
//   * Report and signal rows are ledger records: the real fields live under
//     `body`. Counts keep a reported 0; an absent count is null, never 0.
//   * `last_run` is null when no pass was recorded, never a zero-signal run.
import { get, send, pick } from "./http";

/** The newest Sentinel pass, as `/autonomy/status` summarises it. */
export interface SentinelLastRun {
  /** Capability-ledger record id of the report, or null if not reported. */
  id: string | null;
  /** ISO timestamp of the report's last update, or null if not reported. */
  at: string | null;
  /** Signals counted in that report, or null if not reported. */
  signals: number | null;
}

export interface SupervisorStatus {
  /** The server's own sentinel state string ("idle" today). Null when absent. */
  sentinel: string | null;
  /** Null means no pass has been recorded; it is not a run with zero signals. */
  last_run: SentinelLastRun | null;
  /** Ledger counts. Null when the server did not report them. */
  signals_total: number | null;
  escalations_total: number | null;
  escalations_open: number | null;
}

/** One completed Sentinel pass (a `sentinel_report` ledger record). */
export interface SentinelReport {
  id: string | null;
  /** Ledger state of the record, e.g. "completed". */
  state: string | null;
  /** `updated_at` of the record: when the pass was last written. */
  recorded_at: string | null;
  /** ISO timestamp from the report body. */
  finished_at: string | null;
  signals: number | null;
  escalations: number | null;
  by_kind: Record<string, number>;
  signal_ids: string[];
  escalation_ids: string[];
  checked: {
    scheduled_jobs: boolean | null;
    peer_repository: boolean | null;
  };
}

export interface SentinelReports {
  reports: SentinelReport[];
  count: number;
}

/** One persisted signal (a `sentinel_signal` ledger record). */
export interface SentinelSignal {
  id: string | null;
  /** Ledger state, e.g. "open". */
  state: string | null;
  kind: string | null;
  severity: string | null;
  subject: string | null;
  detail: string | null;
  /** The report that raised this signal. */
  report_id: string | null;
  /** ISO timestamp from the signal body. */
  at: string | null;
  /** `created_at` of the ledger record. */
  recorded_at: string | null;
}

export interface SentinelSignals {
  signals: SentinelSignal[];
  count: number;
}

/** A positive finite number (timestamps use epoch 0 for "never"). */
function numOrNull(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null;
}

/** A finite non-negative count: a reported 0 is a measurement and survives. */
function countOrNull(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null;
}

function strOrNull(v: unknown): string | null {
  return typeof v === "string" && v !== "" ? v : null;
}

function record(v: unknown): Record<string, unknown> {
  return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};
}

function countMap(v: unknown): Record<string, number> {
  return Object.fromEntries(
    Object.entries(record(v)).filter(
      (entry): entry is [string, number] =>
        typeof entry[1] === "number" && Number.isFinite(entry[1]),
    ),
  );
}

function stringList(v: unknown): string[] {
  return Array.isArray(v) ? v.map((item) => String(item)) : [];
}

function toLastRun(v: unknown): SentinelLastRun | null {
  const raw = record(v);
  if (Object.keys(raw).length === 0) return null;
  return {
    id: strOrNull(raw.id),
    at: strOrNull(raw.at),
    signals: countOrNull(raw.signals),
  };
}

/** GET /autonomy/status → sentinel state, last run, signal/escalation counts. */
export async function getSupervisorStatus(): Promise<SupervisorStatus> {
  const d = await get<Record<string, unknown>>("/autonomy/status");
  return {
    sentinel: strOrNull(d.sentinel),
    last_run: toLastRun(d.last_run),
    signals_total: countOrNull(d.signals_total),
    escalations_total: countOrNull(d.escalations_total),
    escalations_open: countOrNull(d.escalations_open),
  };
}

/** Map one ledger record (`{id, state, body, created_at, updated_at, ...}`). */
function toReport(raw: unknown): SentinelReport {
  const entry = record(raw);
  const body = record(entry.body);
  const checked = record(body.checked);
  return {
    id: strOrNull(pick(entry, ["id"], null)),
    state: strOrNull(entry.state),
    recorded_at: strOrNull(entry.updated_at),
    finished_at: strOrNull(body.finished_at),
    signals: countOrNull(body.signals),
    escalations: countOrNull(body.escalations),
    by_kind: countMap(body.by_kind),
    signal_ids: stringList(body.signal_ids),
    escalation_ids: stringList(body.escalation_ids),
    checked: {
      scheduled_jobs:
        typeof checked.scheduled_jobs === "boolean" ? checked.scheduled_jobs : null,
      peer_repository:
        typeof checked.peer_repository === "boolean" ? checked.peer_repository : null,
    },
  };
}

/** GET /autonomy/sentinel/reports → completed passes, newest first. */
export async function getSentinelReports(): Promise<SentinelReports> {
  const d = await get<Record<string, unknown>>("/autonomy/sentinel/reports");
  const raw = Array.isArray(d.reports) ? d.reports : [];
  return {
    reports: raw.map(toReport),
    count: countOrNull(d.count) ?? raw.length,
  };
}

/**
 * POST /autonomy/sentinel/run — run one observe-only pass on the gateway.
 * `auto_heal` is always sent: false = observe-only (the only mode the server
 * runs), true is refused with 422 ("no repair, verification or revert"), so a
 * caller must never read this as a repair pass.
 */
export async function runSentinelPass(autoHeal = false): Promise<SentinelReport> {
  const d = await send<Record<string, unknown>>("/autonomy/sentinel/run", "POST", {
    auto_heal: autoHeal,
  });
  return toReport(d ?? {});
}

/** GET /autonomy/sentinel/signals → signals persisted by Sentinel passes. */
export async function getSentinelSignals(): Promise<SentinelSignals> {
  const d = await get<Record<string, unknown>>("/autonomy/sentinel/signals");
  const raw = Array.isArray(d.signals) ? d.signals : [];
  return {
    signals: raw.map((entry) => {
      const row = record(entry);
      const body = record(row.body);
      return {
        id: strOrNull(pick(row, ["id"], null)),
        state: strOrNull(row.state),
        kind: strOrNull(body.kind),
        severity: strOrNull(body.severity),
        subject: strOrNull(body.subject),
        detail: strOrNull(body.detail),
        report_id: strOrNull(body.report_id),
        at: strOrNull(body.at),
        recorded_at: strOrNull(row.created_at),
      };
    }),
    count: countOrNull(d.count) ?? raw.length,
  };
}
