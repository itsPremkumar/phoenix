"use client";

import { RefreshCw, ShieldCheck } from "lucide-react";
import React, { useCallback, useState } from "react";
import { AgentStatusPanel } from "@/components/AgentStatusPanel";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { Badge, Btn, EmptyState, ErrorBox, Section, SkeletonList, StatCard } from "@/components/ui";
import { optStr } from "@/lib/api-envelope";
import { errMsg } from "@/lib/http";
import { formatCost, formatTokenCount } from "@/lib/runs";
import {
  type FleetWorker,
  fetchAnomaliesStrict,
  fetchFleetWorkers,
  recoverWorker,
} from "@/lib/supervision";
import {
  type ConsoleRun,
  type ConsoleStats,
  fetchConsoleRuns,
  fetchConsoleStats,
  fetchConsoleUsage,
  fetchConsoleUsageRecords,
  fetchOpsVersion,
  USAGE_RECORD_LIMIT,
  type UsageRecordRow,
} from "@/lib/workspace";
import { runLoad } from "./section-helpers";

function Bar(props: { label: string; value: number; max: number }) {
  const pct = props.max > 0 ? Math.min(100, Math.round((props.value / props.max) * 100)) : 0;
  return (
    <div>
      <div className="flex justify-between text-xs text-muted-foreground mb-0.5">
        <span className="truncate min-w-0">{props.label}</span>
        <span className="font-mono ml-2">{props.value.toLocaleString()}</span>
      </div>
      <div className="h-1.5 rounded-full bg-muted overflow-hidden">
        <div className="h-full rounded-full bg-primary" style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}

export function DashboardSection(props: { onOpenThread: (id: string) => void }) {
  const [stats, setStats] = useState<ConsoleStats | null>(null);
  const [runs, setRuns] = useState<ConsoleRun[]>([]);
  const [series, setSeries] = useState<Array<{ day: string; tokens: number }>>([]);
  const [byModel, setByModel] = useState<
    Array<{ model: string; tokens: number; cost: number | null }>
  >([]);
  const [version, setVersion] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    await runLoad(
      setLoading,
      setError,
      () =>
        Promise.all([
          fetchConsoleStats(),
          fetchConsoleRuns(15),
          fetchConsoleUsage(),
          fetchOpsVersion(),
        ]),
      ([s, r, u, v]) => {
        setStats(s);
        setRuns(r);
        setSeries(u.series.slice(-14));
        setByModel(u.byModel.slice(0, 8));
        setVersion(v);
      },
    );
  }, []);

  useInitialLoad(load);

  const maxTokens = Math.max(1, ...series.map((p) => p.tokens));

  return (
    <Section
      /* This Section is the whole page: nothing renders above it, so it owns
         the page's single h1 instead of leaving the dashboard heading-less. */
      headingLevel={1}
      title="Usage & activity"
      hint="How much the team has worked, which models it used, and what it cost. Needs a SQL database backend — shows an error on in-memory deployments."
      actions={
        <>
          {version && <Badge tone="gray">server {version}</Badge>}
          <Btn variant="ghost" onClick={() => void load()}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
        </>
      }
    >
      {error && <ErrorBox message={error} onRetry={() => void load()} />}

      {/* Agent status runs on its own endpoints, so it stays visible even when usage stats fail. */}
      <AgentStatusPanel />

      {loading ? (
        <SkeletonList rows={5} />
      ) : !stats ? (
        <EmptyState
          title="No data"
          hint="Usage reporting needs a SQL database on the server."
          action={
            <Btn variant="ghost" onClick={() => void load()}>
              Try again
            </Btn>
          }
        />
      ) : (
        <>
          <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
            <StatCard label="Runs" value={stats.runs.toLocaleString()} />
            <StatCard label="Conversations" value={stats.threads.toLocaleString()} />
            <StatCard
              label="Agents"
              value={stats.agents === null ? "—" : stats.agents.toLocaleString()}
              sub={
                stats.agents === null
                  ? (stats.agentsReason ?? "the Gateway did not report a count")
                  : undefined
              }
            />
            <StatCard label="Tokens" value={stats.tokens.toLocaleString()} />
            <StatCard
              label="Cost"
              value={
                stats.cost !== null
                  ? `${stats.cost.toFixed(2)}${stats.currency ? ` ${stats.currency}` : ""}`
                  : ""
              }
              sub={stats.cost === null ? "no pricing set" : undefined}
            />
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
            <div className="rounded-2xl border border-border/60 bg-card p-4 space-y-2">
              <p className="text-xs font-semibold">Tokens per day (last 14)</p>
              {series.length === 0 ? (
                <p className="text-xs text-muted-foreground">No daily data yet.</p>
              ) : (
                series.map((p) => (
                  <Bar key={p.day} label={p.day} value={p.tokens} max={maxTokens} />
                ))
              )}
            </div>
            <div className="rounded-2xl border border-border/60 bg-card p-4">
              <p className="text-xs font-semibold mb-2">By model</p>
              {byModel.length === 0 ? (
                <p className="text-xs text-muted-foreground">No per-model data yet.</p>
              ) : (
                <div className="space-y-2">
                  {byModel.map((m) => (
                    <div key={m.model} className="flex items-center gap-2 text-xs">
                      <span className="font-mono flex-1 min-w-0 truncate">{m.model}</span>
                      <span className="font-mono text-muted-foreground">
                        {m.tokens.toLocaleString()} tok
                      </span>
                      {/*
                        This used to be `{m.cost !== null && <span>…</span>}`,
                        which rendered *nothing* for an unpriced model. A missing
                        cell beside a tokens number reads as "zero cost" and
                        leaves the row unexplained, so the absence is now named.
                      */}
                      <span className="font-mono text-muted-foreground/80">
                        {m.cost !== null ? `${m.cost.toFixed(3)}` : "cost not priced"}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>

          <WatchdogBlock />

          <div className="rounded-2xl border border-border/60 bg-card p-4">
            <p className="text-xs font-semibold mb-2">Recent runs</p>{" "}
            {runs.length === 0 ? (
              <p className="text-xs text-muted-foreground">No runs recorded yet.</p>
            ) : (
              <div className="space-y-1.5">
                {runs.map((r) => (
                  <div
                    key={r.run_id}
                    className="flex items-center gap-2 text-xs rounded-lg bg-muted/40 px-2.5 py-1.5 flex-wrap"
                  >
                    <Badge
                      tone={r.status === "success" || r.status === "completed" ? "green" : "gray"}
                    >
                      {r.status}
                    </Badge>
                    <button
                      type="button"
                      onClick={() => r.thread_id && props.onOpenThread(r.thread_id)}
                      className="font-medium flex-1 min-w-32 text-left truncate hover:text-primary"
                      title={r.thread_id}
                    >
                      {/* The server named no title for this run, so there is
                          nothing to show. An empty button would read as a
                          broken row. */}
                      {r.thread_title ?? "not reported"}
                    </button>
                    {/* The server named no model for this run. "not reported" is
                        the honest cell; the old `"—"` fallback meant the same
                        glyph as an absent cost and an unknown status. */}
                    <span className="font-mono text-muted-foreground">
                      {r.model ?? "not reported"}
                    </span>
                    {/*
                      `r.tokens > 0 ? … : ""` left an empty cell for a run the
                      server reported as 0 tokens. An empty cell next to a model
                      name reads as "not measured" to one reader and as "zero"
                      to the next; the server's own number is a real answer, so
                      it is rendered either way.
                    */}
                    <span className="font-mono text-muted-foreground">{`${r.tokens.toLocaleString()} tok`}</span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </>
      )}

      {/* Its own endpoint and its own states, so it stays visible even when the
          aggregate dashboard read fails. */}
      <UsageRecordsTable />
    </Section>
  );
}

/** Records per page in the usage table. */
const USAGE_PAGE_SIZE = 10;

/**
 * The individual usage records behind the aggregate dashboard.
 *
 * `GET /api/usage` has no cursor, so one read returns the newest
 * `USAGE_RECORD_LIMIT` rows and this table pages through them. A failed read is
 * an error, never an empty table; an unpriced row says "unpriced" instead of
 * showing a zero the server never measured.
 */
function UsageRecordsTable() {
  const [rows, setRows] = useState<UsageRecordRow[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [page, setPage] = useState(0);

  const load = useCallback(async () => {
    await runLoad(
      setLoading,
      setError,
      fetchConsoleUsageRecords,
      (next) => {
        setRows(next);
        setPage(0);
      },
      () => {
        // A failed read is not an empty list: clear the rows so stale data is
        // never presented as the answer to this request.
        setRows(null);
      },
    );
  }, []);

  useInitialLoad(load);

  const pageCount = rows ? Math.max(1, Math.ceil(rows.length / USAGE_PAGE_SIZE)) : 1;
  const current = Math.min(page, pageCount - 1);
  const visible = rows
    ? rows.slice(current * USAGE_PAGE_SIZE, (current + 1) * USAGE_PAGE_SIZE)
    : [];

  const costCell = (row: UsageRecordRow): string => {
    if (row.costMicros === null) return "unpriced";
    const text = formatCost(row.costMicros / 1_000_000, null);
    if (text === null) return "unpriced";
    return row.costUnknown ? `${text} (partial)` : text;
  };

  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4 space-y-2">
      <div className="flex items-center gap-2">
        <p className="text-xs font-semibold flex-1">Usage records</p>
        <Btn variant="ghost" onClick={() => void load()}>
          <RefreshCw className="size-3.5" /> Reload
        </Btn>
      </div>
      {error ? (
        <ErrorBox message={`Usage records unavailable — ${error}`} onRetry={() => void load()} />
      ) : loading ? (
        <p className="text-xs text-muted-foreground">Loading usage records…</p>
      ) : !rows || rows.length === 0 ? (
        <p className="text-xs text-muted-foreground">No usage records yet.</p>
      ) : (
        <>
          <div className="overflow-x-auto">
            <table className="w-full text-xs text-left">
              <thead className="text-muted-foreground">
                <tr>
                  <th className="py-1 pr-3">When</th>
                  <th className="py-1 pr-3">Model</th>
                  <th className="py-1 pr-3">Provider</th>
                  <th className="py-1 pr-3">Run</th>
                  <th className="py-1 pr-3">Tokens in</th>
                  <th className="py-1 pr-3">Tokens out</th>
                  <th className="py-1 pr-3">Cost</th>
                </tr>
              </thead>
              <tbody>
                {visible.map((row, index) => (
                  <tr
                    key={row.id ?? `${current}-${index}`}
                    className="border-t border-border/60 align-top"
                  >
                    <td className="py-1.5 pr-3 whitespace-nowrap">{row.at ?? "not reported"}</td>
                    <td className="py-1.5 pr-3 font-mono">{row.model ?? "not reported"}</td>
                    <td className="py-1.5 pr-3">{row.provider ?? "not reported"}</td>
                    <td className="py-1.5 pr-3 font-mono">{row.runId ?? "no run"}</td>
                    <td className="py-1.5 pr-3 tabular-nums">
                      {formatTokenCount(row.inputTokens)}
                    </td>
                    <td className="py-1.5 pr-3 tabular-nums">
                      {formatTokenCount(row.outputTokens)}
                    </td>
                    <td className="py-1.5 pr-3 tabular-nums">{costCell(row)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            <span className="flex-1">
              Rows {current * USAGE_PAGE_SIZE + 1}–
              {Math.min(rows.length, (current + 1) * USAGE_PAGE_SIZE)} of {rows.length}
              {rows.length >= USAGE_RECORD_LIMIT
                ? ` (the newest ${USAGE_RECORD_LIMIT}; older records are not shown)`
                : ""}
            </span>
            <Btn variant="ghost" disabled={current === 0} onClick={() => setPage(current - 1)}>
              Prev
            </Btn>
            <Btn
              variant="ghost"
              disabled={current >= pageCount - 1}
              onClick={() => setPage(current + 1)}
            >
              Next
            </Btn>
          </div>
        </>
      )}
    </div>
  );
}

function WatchdogBlock() {
  const [workers, setWorkers] = React.useState<FleetWorker[]>([]);
  const [anomalies, setAnomalies] = React.useState<Array<Record<string, unknown>>>([]);
  const [loaded, setLoaded] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const [msg, setMsg] = React.useState<string | null>(null);

  const load = useCallback(async () => {
    setError(null);
    setLoaded(false);
    try {
      const [w, a] = await Promise.all([fetchFleetWorkers(), fetchAnomaliesStrict()]);
      setWorkers(w);
      setAnomalies(a);
    } catch (e) {
      // A failed watchdog fetch must say so — it is not the same as "no anomalies".
      setWorkers([]);
      setAnomalies([]);
      setError(errMsg(e));
    } finally {
      setLoaded(true);
    }
  }, []);

  useInitialLoad(load);

  if (!loaded) {
    return (
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <p className="text-xs font-semibold">Safety watchdog</p>
        <p className="text-xs text-muted-foreground mt-1">Checking worker liveness…</p>
      </div>
    );
  }

  if (error) {
    return (
      <div className="rounded-2xl border border-border/60 bg-card p-4 space-y-2">
        <p className="text-xs font-semibold">Safety watchdog</p>
        <ErrorBox message={`Watchdog status unavailable — ${error}`} onRetry={() => void load()} />
      </div>
    );
  }

  // Liveness is not health, and an unobserved subsystem is not a passing one.
  // `anomalies.length === 0` was painted green with a green shield whether or not
  // any worker had ever reported in. With zero workers the watchdog has not
  // observed anything, so "no anomalies" is the absence of a measurement: it
  // gets a neutral badge and the shield loses its success colour. The body copy
  // below already said this in words; the badge contradicted it.
  const observed = workers.length > 0;
  const issues = anomalies.length > 0;

  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4 space-y-2">
      <div className="flex items-center gap-2">
        <ShieldCheck
          className={`size-4 ${observed && !issues ? "text-agent-status-online" : "text-muted-foreground"}`}
        />
        <p className="text-xs font-semibold flex-1">Safety watchdog</p>
        <Badge tone={issues ? "amber" : observed ? "green" : "gray"}>
          {issues
            ? `${anomalies.length} issue${anomalies.length > 1 ? "s" : ""}`
            : observed
              ? "no anomalies"
              : "no workers reporting"}
        </Badge>
      </div>
      {msg && <p className="text-xs text-agent-status-online">{msg}</p>}
      <p className="text-xs text-muted-foreground">
        {workers.length} worker{workers.length === 1 ? "" : "s"} reporting in.
      </p>
      {anomalies.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          {workers.length === 0
            ? "No heartbeats received yet, so there are no anomalies to report."
            : "Workers are reporting in normally. Frozen or looping workers appear here with a one-tap fix."}
        </p>
      ) : (
        <div className="space-y-1.5">
          {anomalies.slice(0, 8).map((a, i) => {
            const worker = optStr(a["worker_id"]) ?? optStr(a["worker"]) ?? "worker";
            const anomaly =
              optStr(a["anomaly_type"]) ??
              optStr(a["type"]) ??
              optStr(a["description"]) ??
              "anomaly";
            return (
              <div
                key={`${worker}-${anomaly}`}
                className="flex items-center gap-2 rounded-xl bg-muted/40 px-3 py-2 flex-wrap"
              >
                <span className="text-xs font-mono font-semibold flex-1 min-w-32">{worker}</span>
                <span className="text-xs text-muted-foreground flex-1 min-w-40">
                  {anomaly.slice(0, 120)}
                </span>
                <Btn
                  variant="ghost"
                  onClick={() => {
                    void recoverWorker(worker)
                      .then(() => {
                        setMsg(`Recovery started for ${worker}.`);
                        setAnomalies((prev) => prev.filter((_, j) => j !== i));
                      })
                      .catch((e) => setMsg(errMsg(e)));
                  }}
                >
                  Fix it
                </Btn>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
