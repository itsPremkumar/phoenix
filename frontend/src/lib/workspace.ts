import { asList, get, pick } from "./http";

/**
 * A capability the Gateway reported as enabled, disabled, or did not report.
 *
 * `null` is not decoration. This used to be `boolean` with
 * `catch { return { ...all false } }`, so a *failed* `/features` read produced
 * four "Disabled" badges in Settings — indistinguishable from a Gateway that
 * had genuinely measured every capability as off. That inverts the rule the
 * frontend guide states ("a control that is off by default renders as off, with
 * the reason it is off" and "silence is not success"): the honest rendering of
 * an unanswered question is "unknown", not "off".
 */
export interface FeatureFlags {
  agentsApi: boolean | null;
  browserControl: boolean | null;
  mcpTasks: boolean | null;
  subagentBatches: boolean | null;
}

/** Read one capability block, mapping an absent/invalid value to `null`. */
function capability(raw: unknown, keys: string[]): boolean | null {
  const value = pick(raw as Record<string, unknown>, keys, null);
  return typeof value === "boolean" ? value : null;
}

export async function fetchFeatures(): Promise<FeatureFlags> {
  try {
    const d = await get<Record<string, unknown>>("/features");
    return {
      agentsApi: capability(d["agents_api"], ["enabled"]),
      browserControl: capability(d["browser_control"], ["enabled"]),
      mcpTasks: capability(d["mcp_tasks"], ["enabled"]),
      subagentBatches: capability(d["subagent_batches"], ["worker_running", "enabled"]),
    };
  } catch {
    // Every capability becomes "not reported" rather than "off".
    return { agentsApi: null, browserControl: null, mcpTasks: null, subagentBatches: null };
  }
}

export interface ConsoleStats {
  runs: number;
  threads: number;
  /**
   * `null` is NOT zero.
   *
   * The Gateway counts runs/threads/tokens with SQL COUNT()/SUM(), so a failure
   * there fails the whole route instead of answering a number — `?? 0` below is
   * unreachable for them. `total_agents` is the exception: it comes from a
   * filesystem scan that degrades to `null` + `total_agents_reason` rather than
   * 500ing the dashboard, so it is the one counter that can arrive unreadable.
   * It stayed `number` here and was coerced with `?? 0`, which turned a failed
   * read into a measured "0 custom agent profiles" — while the vitals tooltip
   * claimed the opposite. It is nullable now, and both callers say
   * "not reported".
   */
  agents: number | null;
  agentsReason: string | null;
  tokens: number;
  cost: number | null;
  currency: string | null;
  raw: Record<string, unknown>;
}

/**
 * A count the server may simply not have sent.
 *
 * The Gateway's `/console/stats` answers real numbers for runs, threads, agents
 * and tokens, so `?? 0` is defensible there. The cost fields are different: the
 * live response is `{"total_cost": null, "currency": null}` whenever no
 * `model_pricing` is configured, and `?? 0` would turn "the server priced
 * nothing" into a confident `$0.00`.
 */
function count(d: Record<string, unknown>, keys: string[]): number | null {
  const raw = pick(d, keys, null);
  const n = Number(raw);
  return raw === null || !Number.isFinite(n) ? null : n;
}

export async function fetchConsoleStats(): Promise<ConsoleStats> {
  const d = await get<Record<string, unknown>>("/console/stats");
  // The counters are the server's. The agent roster is the one that can
  // arrive unreadable, and it travels with the reason it could not be read,
  // so a failed read is never a measured zero.
  return {
    runs: count(d, ["runs", "total_runs"]) ?? 0,
    threads: count(d, ["threads", "total_threads"]) ?? 0,
    agents: count(d, ["agents", "total_agents"]),
    agentsReason: (d["total_agents_reason"] as string | null) ?? null,
    tokens: count(d, ["tokens", "total_tokens"]) ?? 0,
    // `null` here means the server reported no total. It is NOT a zero, and it
    // is the only honest reading of an unpriced workspace.
    cost: (d["cost"] as number | null) ?? (d["total_cost"] as number | null) ?? null,
    currency: (d["currency"] as string | null) ?? null,
    raw: d,
  };
}

/**
 * One row of `GET /console/runs`.
 *
 * `model` and `tokens` used to fall back to `"—"` and `0`, which put the same
 * dash in the model column that an absent cost produced elsewhere in the UI: a
 * real zero, a name the server omitted, and a value that was never sent all
 * rendered the same. `model` is now `null` when the server named no model, so
 * the caller can say "not reported" instead of printing a glyph that means
 * three things.
 */
export interface ConsoleRun {
  run_id: string;
  thread_id: string;
  /**
   * The conversation's title, or `null` when the conversation is gone.
   * A missing title is not an empty one.
   */
  thread_title: string | null;
  status: string;
  /** null = the server named no model for this run. Never `"—"`. */
  model: string | null;
  tokens: number;
  cost: number | null;
  created_at: string;
}

export async function fetchConsoleRuns(limit = 30): Promise<ConsoleRun[]> {
  const d = await get<{ data?: ConsoleRun[] }>(`/console/runs?limit=${limit}`);
  // The rows are the server's: the run's own identity, the conversation's
  // title, the state, the model, the tokens and the cost.
  return asList(d, ["runs", "data"]) as unknown as ConsoleRun[];
}

export interface UsagePoint {
  day: string;
  tokens: number;
}

export interface UsageBreakdown {
  model: string;
  tokens: number;
  cost: number | null;
}

/**
 * The daily series and per-model breakdown.
 *
 * The envelope is `ConsoleUsageResponse` (backend/app/gateway/routers/console.py:105):
 * `days` is a LIST, and `by_model` is a DICT keyed by model id — not a list of
 * objects. This reader looked for `daily`/`series` (never sent) and fed
 * `by_model` to `asList`, which only accepts an array, so both fell through to
 * `[]`. A 200 carrying 14 days of real usage rendered as "No daily data yet."
 * and "No per-model data yet." with no error anywhere: the one surface whose
 * whole job is reporting measurement claimed there was none.
 */
export async function fetchConsoleUsage(): Promise<{
  series: UsagePoint[];
  byModel: UsageBreakdown[];
}> {
  // `/console/usage` returns only totals; the chart data lives in
  // `/usage/dashboard` (daily[] + models[]). Ask for the endpoint that
  // actually carries the series instead of rendering "No daily data yet."
  const d = await get<Record<string, unknown>>("/usage/dashboard");
  const series = asList(d["daily"] ?? d["days"] ?? d["series"], []).map((p) => ({
    day: String(pick(p, ["day", "date"], "")),
    tokens:
      Number(pick(p, ["tokens", "total_tokens"], 0)) ||
      Number(p["input_tokens"] ?? 0) + Number(p["output_tokens"] ?? 0),
  }));
  // `by_model` is keyed by model id, so the map's KEY is the model name — a
  // plain `asList` here dropped every row. Accept either shape, and keep the
  // server's `cost: null` (unpriced) as null rather than 0.
  const byModelRaw = d["by_model"] ?? d["models"] ?? d["breakdown"];
  const byModelRows: Array<Record<string, unknown>> = Array.isArray(byModelRaw)
    ? (byModelRaw as Array<Record<string, unknown>>)
    : byModelRaw && typeof byModelRaw === "object"
      ? Object.entries(byModelRaw as Record<string, unknown>).map(([model, value]) => ({
          model,
          ...(value && typeof value === "object" ? (value as Record<string, unknown>) : {}),
        }))
      : [];
  const byModel = byModelRows.map((m) => ({
    model: String(pick(m, ["model", "model_name"], "unknown")),
    tokens:
      Number(pick(m, ["tokens", "total_tokens"], 0)) ||
      Number(m["input_tokens"] ?? 0) + Number(m["output_tokens"] ?? 0),
    cost:
      (m["cost"] as number | null) ??
      (m["cost_micros"] != null ? Number(m["cost_micros"]) / 1_000_000 : null),
  }));
  return { series, byModel };
}

/**
 * One row of `GET /api/usage`'s `data[]`.
 *
 * Every field is nullable because the mapping never invents a value: a field
 * the server omitted stays `null` and the view says "not reported" instead of
 * printing a plausible model name or a zero token count. `costMicros` is the
 * persisted micro-USD price; `costUnknown` is the server's explicit marker
 * (AL-06) that the row was unpriced, so an absent cost and a measured `0` stay
 * distinguishable.
 */
export interface UsageRecordRow {
  id: string | null;
  at: string | null;
  runId: string | null;
  provider: string | null;
  model: string | null;
  inputTokens: number | null;
  outputTokens: number | null;
  costMicros: number | null;
  costUnknown: boolean;
}

/**
 * How many usage records the view asks for. The route clamps to 1..500 and
 * returns the newest rows first, so this is also the disclosure threshold:
 * at exactly this many rows the view says older records were not fetched.
 */
export const USAGE_RECORD_LIMIT = 100;

function textOrNull(raw: unknown): string | null {
  return typeof raw === "string" && raw.length > 0 ? raw : null;
}

function numberOrNull(raw: unknown): number | null {
  if (raw === null || raw === undefined) return null;
  const value = Number(raw);
  return Number.isFinite(value) ? value : null;
}

/**
 * The individual usage records behind the dashboard aggregate.
 *
 * `GET /api/usage` is owner-scoped by the API and answers the compatibility
 * envelope `{scope, totals, data}`; only `data` is read here. The route has no
 * cursor or offset, so the caller receives the most recent `limit` rows and
 * pages through them locally rather than pretending to walk the whole table.
 */
export async function fetchConsoleUsageRecords(
  limit = USAGE_RECORD_LIMIT,
  runId?: string,
): Promise<UsageRecordRow[]> {
  const bounded = Number.isFinite(limit)
    ? Math.min(500, Math.max(1, Math.round(limit)))
    : USAGE_RECORD_LIMIT;
  const params = new URLSearchParams({ limit: String(bounded) });
  if (runId) params.set("run_id", runId);
  const d = await get<Record<string, unknown>>(`/usage?${params.toString()}`);
  return asList(d, ["data", "records"]).map((row) => ({
    id: textOrNull(row["id"]),
    at: textOrNull(row["ts"] ?? row["at"] ?? row["created_at"]),
    runId: textOrNull(row["run_id"]),
    provider: textOrNull(row["provider"]),
    model: textOrNull(row["model"]),
    inputTokens: numberOrNull(row["input_tokens"]),
    outputTokens: numberOrNull(row["output_tokens"]),
    costMicros: numberOrNull(row["cost_micros"]),
    // A missing cost is unknown, never a measured zero. The server's explicit
    // marker wins when it is present.
    costUnknown:
      row["cost_unknown"] === true ||
      row["cost_micros"] === null ||
      row["cost_micros"] === undefined,
  }));
}

export interface OpsStatus {
  version: string;
  uptime: string;
  serverTime: string;
  docsEnabled: boolean;
  raw: Record<string, unknown>;
}

export async function fetchOpsVersion(): Promise<string> {
  try {
    const d = await get<Record<string, unknown>>("/ops/version");
    return String(pick(d, ["version", "alpha_version"], "unknown"));
  } catch {
    return "unknown";
  }
}

export async function fetchOpsStatus(): Promise<OpsStatus> {
  const d = await get<Record<string, unknown>>("/ops/status");
  return {
    version: "",
    uptime: String(pick(d, ["uptime", "uptime_seconds"], "—")),
    serverTime: String(pick(d, ["server_time", "now"], "")),
    docsEnabled: Boolean(pick(d, ["docs_enabled", "GATEWAY_ENABLE_DOCS"], false)),
    raw: d,
  };
}

export interface EvolutionIdentity {
  agentId: string;
  alphaVersion: string;
  gitCommit: string;
  repositoryUrl: string;
  repositoryBranch: string;
  releaseChannel: string;
  updateState: string;
  raw: Record<string, unknown>;
}

export async function fetchEvolutionIdentity(): Promise<EvolutionIdentity> {
  try {
    const d = await get<Record<string, unknown>>("/evolution/identity");
    const repo = (d["repository"] ?? {}) as Record<string, unknown>;
    return {
      agentId: String(pick(d, ["agentId"], "unknown")),
      alphaVersion: String(pick(d, ["alphaVersion"], "unknown")),
      gitCommit: String(pick(d, ["gitCommit"], "unknown")),
      repositoryUrl: String(pick(repo, ["url"], "unknown")),
      repositoryBranch: String(pick(repo, ["defaultBranch"], "unknown")),
      releaseChannel: String(pick(d, ["releaseChannel"], "unknown")),
      updateState: String(pick(d, ["updateState"], "unknown")),
      raw: d,
    };
  } catch {
    return {
      agentId: "unknown",
      alphaVersion: "unknown",
      gitCommit: "unknown",
      repositoryUrl: "unknown",
      repositoryBranch: "unknown",
      releaseChannel: "unknown",
      updateState: "unknown",
      raw: {},
    };
  }
}
