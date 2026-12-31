import { get } from "./http";

/**
 * Real-work validation progress: what the agent was actually asked to do, and
 * whether it did it.
 *
 * This is the operator's answer to "is the system working?" and it is served at
 * `GET /api/ops/reliability` from the run rows the Gateway actually read. The
 * route reports both the run counts (`runs`, `completed`, `failed`,
 * `cancelled`, `success_rate`) and the workload matrix derived from the same
 * rows; this client reads either shape and never invents the one that is
 * absent.
 *
 * The honesty rules this client enforces, each of which has a tempting wrong
 * reading:
 *
 * - **A verdict word is never mapped to a known set.** The server forwards the
 *   monitor's own word verbatim, so a verdict added by a newer monitor reaches
 *   the view instead of being snapped to PASS or FAIL.
 * - **`total` stays `null` when the server read nothing.** The server sends
 *   `null` (not `0`) when it could not read the ledger, because "I looked and
 *   found no workloads" and "I could not look" lead to opposite decisions. A
 *   view that rendered the first as "all clear" would be the exact defect this
 *   surface exists to catch.
 * - **A failed read rejects.** It never resolves to a zeroed matrix that reads
 *   as a healthy one.
 * - **`reason` travels with the absence**, so an unread ledger is diagnosable
 *   from the payload alone.
 */

/** One adjudicated workload attempt. */
interface ReliabilityWorkload {
  /** Workload key, e.g. `A`. */
  key: string;
  title: string | null;
  /** Workload class (coding, research, multi-agent, ...) or null when absent. */
  kind: string | null;
  /** The monitor's own word, verbatim and unrecognised-friendly. */
  verdict: string;
  /** Why that verdict, in the monitor's words. */
  detail: string | null;
  runId: string | null;
  threadId: string | null;
  /** Measured duration in seconds, or null when nothing was measured. */
  elapsedSeconds: number | null;
  /** The model that served the run, or null when no run produced one. */
  model: string | null;
  /** The Gateway's own failure text, bounded server-side. */
  serverError: string | null;
  /** When the monitor adjudicated it, ISO 8601. */
  checkedAt: string | null;
}

export interface ReliabilityMatrix {
  /** False when the Gateway could not read the ledger at all. */
  reported: boolean;
  /** Machine-readable: `reported`, `ledger_not_found`, `ledger_unreadable`. */
  reason: string;
  /** Where the Gateway looked, so a missing file is diagnosable. */
  ledgerPath: string | null;
  /** Workloads recorded, or null when nothing was read — never 0 for that. */
  total: number | null;
  /** Evidence checks that passed, or null when nothing was read. */
  passed: number | null;
  /** Failed, errored or unverified workloads, or null when nothing was read. */
  broken: number | null;
  /** Count per verdict word, as the server measured them. */
  counts: Record<string, number>;
  /** Rows this response carries. */
  returned: number;
  /** True when the ledger held more rows than the response bound allows. */
  truncated: boolean;
  workloads: ReliabilityWorkload[];
  /** The server's reason in words, for the view to disclose. */
  reasonText: string;
  /** Run rows the Gateway read (`runs` on the wire), or null when it did not say. */
  runs: number | null;
  /** Runs that completed. */
  completed: number | null;
  /** Runs that failed. */
  failed: number | null;
  /** Runs that were cancelled. */
  cancelled: number | null;
  /**
   * `completed / runs`, or null when it is not measurable.
   *
   * A rate over zero runs is NOT a perfect score: the route answered `1.0` for
   * an empty ledger, and "100%" is the one reading an empty ledger must never
   * get. The raw wire value is kept only when at least one run exists.
   */
  successRate: number | null;
  /** Why `successRate` is null, when it is. */
  successRateReason: string | null;
}

const REASON_TEXT: Record<string, string> = {
  reported: "The Gateway read the workload ledger.",
  ledger_not_found:
    "No workload ledger exists yet. Nothing has been measured — this is NOT a passing matrix. Start the monitor to produce one.",
  ledger_unreadable:
    "The workload ledger exists but could not be read, so no workload is accounted for. This is a failed read, not an empty result.",
};

/** Verdict words that mean "this did not work". Unknown words are never assumed to pass. */

import type { Rec } from "./api-envelope";

function rec(value: unknown): Rec {
  return value && typeof value === "object" ? (value as Rec) : {};
}

function str(value: unknown): string | null {
  return typeof value === "string" && value !== "" ? value : null;
}

function num(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** A finite count, or null. `0` is a real measured zero and is preserved. */
function count(value: unknown): number | null {
  return num(value);
}

function toWorkload(raw: unknown, index: number): ReliabilityWorkload {
  const d = rec(raw);
  return {
    // A row with no key still needs an identity; the index keeps it visible
    // rather than rendering an unnamed row.
    key: str(d["workload"]) ?? `row ${index + 1}`,
    title: str(d["title"]),
    kind: str(d["kind"]),
    // Preserved verbatim: a verdict this build has never heard of is shown as
    // the monitor wrote it rather than coerced into a known bucket.
    verdict: str(d["verdict"]) ?? "UNKNOWN",
    detail: str(d["detail"]),
    runId: str(d["run_id"]),
    threadId: str(d["thread_id"]),
    elapsedSeconds: num(d["elapsed_s"]),
    model: str(d["model"]),
    serverError: str(d["server_error"]),
    checkedAt: str(d["checked_at"]),
  };
}

export function toReliability(body: unknown): ReliabilityMatrix {
  const d = rec(body);
  const rows = Array.isArray(d["workloads"]) ? d["workloads"] : [];
  const counts: Record<string, number> = {};
  const rawCounts = rec(d["counts"]);
  for (const [verdict, value] of Object.entries(rawCounts)) {
    const measured = num(value);
    if (measured !== null) counts[verdict] = measured;
  }
  const reason = str(d["reason"]) ?? "unknown";

  // The route's own run counts. They are the primary reading; the matrix
  // fields are a richer view of the same runs. Each field falls back to the
  // other shape so an older or newer Gateway still renders a real number
  // instead of a blank.
  const runs = num(d["runs"]);
  const completed = num(d["completed"]);
  const failed = num(d["failed"]);
  const cancelled = num(d["cancelled"]);
  const total = count(d["total"]) ?? runs;
  const passed = count(d["passed"]) ?? completed;
  // A run that neither completed nor was cancelled is failed or unverified;
  // both are "not passing". Derived only when every count needed was reported.
  const broken =
    count(d["broken"]) ??
    (runs !== null && completed !== null && cancelled !== null
      ? Math.max(0, runs - completed - cancelled)
      : null);

  const rawRate = num(d["success_rate"]);
  const measuredRuns = runs ?? total;
  const successRate = measuredRuns === 0 ? null : rawRate;
  const successRateReason =
    measuredRuns === 0
      ? "No runs were recorded, so a success rate would be a rate over nothing - it is not measurable."
      : rawRate === null
        ? "The Gateway did not report a success rate."
        : null;

  return {
    // A body carrying run counts is an answered read even when the older
    // payload had no `reported` flag; only an explicit `false` is a failure.
    reported: d["reported"] === true || (d["reported"] === undefined && measuredRuns !== null),
    reason,
    ledgerPath: str(d["ledger_path"]),
    total,
    passed,
    broken,
    counts,
    returned: num(d["returned"]) ?? rows.length,
    truncated: d["truncated"] === true,
    workloads: rows.map(toWorkload),
    reasonText: REASON_TEXT[reason] ?? `The Gateway reported an unfamiliar reason "${reason}".`,
    runs,
    completed,
    failed,
    cancelled,
    successRate,
    successRateReason,
  };
}

/** Read the matrix. Rejects on failure; it never resolves to an empty matrix. */
export async function fetchReliability(): Promise<ReliabilityMatrix> {
  return toReliability(await get<unknown>("/ops/reliability"));
}

/** How one verdict should read in the view. */
export interface VerdictTone {
  tone: "green" | "red" | "amber" | "gray";
  label: string;
  /** True when the operator should treat this as needing attention. */
  broken: boolean;
}

/**
 * Map a verdict word to a tone.
 *
 * An unrecognised word is deliberately **amber and treated as broken**, not
 * green: this build cannot know what an unknown verdict means, and assuming it
 * is fine is the failure this whole surface exists to prevent. `SKIP` is the one
 * known word that is neither — it means the workload was not attempted.
 */
export function verdictTone(verdict: string): VerdictTone {
  switch (verdict) {
    case "PASS":
      return { tone: "green", label: "PASS", broken: false };
    case "FAIL":
      return { tone: "red", label: "FAIL", broken: true };
    case "ERROR":
      return { tone: "red", label: "ERROR", broken: true };
    case "UNVERIFIED":
      return { tone: "amber", label: "UNVERIFIED", broken: true };
    case "SKIP":
      return { tone: "gray", label: "SKIP", broken: false };
    default:
      return { tone: "amber", label: verdict || "UNKNOWN", broken: true };
  }
}

/** A rate as a percentage, without inventing precision the count cannot back. */
export function formatSuccessRate(rate: number | null): string {
  if (rate === null || !Number.isFinite(rate)) return "not reported";
  return `${Math.round(rate * 100)}%`;
}

/**
 * The headline sentence, which must never read as healthy on an unread matrix.
 *
 * The run counts are rendered when they were reported, and a success rate is
 * quoted only when it is measurable: an empty ledger's `1.0` is dropped by
 * `toReliability` rather than shown as a perfect score.
 */
export function matrixHeadline(matrix: ReliabilityMatrix): {
  value: string;
  tone: VerdictTone["tone"];
  detail: string;
} {
  if (!matrix.reported) {
    return { value: "not reported", tone: "gray", detail: matrix.reasonText };
  }
  const total = matrix.total ?? 0;
  const passed = matrix.passed ?? 0;
  const broken = matrix.broken ?? 0;
  if (total === 0) {
    return {
      value: "no workloads yet",
      tone: "gray",
      detail:
        "The ledger is readable but holds no workload yet. Nothing has been validated, so nothing can be reported as passing.",
    };
  }
  const rate =
    matrix.successRate === null
      ? (matrix.successRateReason ?? "The success rate was not reported.")
      : `Success rate ${formatSuccessRate(matrix.successRate)} (${matrix.completed ?? "?"} completed, ${matrix.failed ?? "?"} failed, ${matrix.cancelled ?? "?"} cancelled of ${matrix.runs ?? total} runs).`;
  return {
    value: `${passed}/${total} passed`,
    tone: broken > 0 ? (passed === 0 ? "red" : "amber") : "green",
    detail:
      broken === 0
        ? `Every ${total} recorded workload's evidence check passed. ${rate}`
        : `${broken} of ${total} recorded workloads did not pass. The verdict is the evidence check's, not the run's status code. ${rate}`,
  };
}
