"use client";
import { useNoticeTimer } from "@/lib/use-notice";
import { stampOr } from "@/lib/time";

// SupervisorSection — the AutonomySupervisor + Sentinel repair loop, finally visible.
//
// Every number on this page comes from the real gateway endpoints in
// backend/app/gateway/routers/autonomy.py:
//   GET  /api/autonomy/status           — live per-loop counters + request-time config flags
//   GET  /api/autonomy/sentinel/reports — durable report journal (fail-closed reads)
//   POST /api/autonomy/sentinel/run     — one real pass; auto_heal defaults to OFF here
//   GET  /api/autonomy/sentinel/signals — observe-only collection (nothing is fixed)
//
// Honesty rules enforced on this page:
//   * A loop that has never run shows "never run" (never epoch 0 or a fake green).
//   * A disabled loop says "disabled — enable in autonomy config"; the plan's
//     default is disabled, so the common case is honest, not a fake "healthy".
//   * An unavailable config block renders the server's real error, never "off".
//   * A corrupt/unreadable report journal shows the gateway's 500 detail
//     (file + line) instead of an empty history.
//   * The repair pass is opt-in per click and labelled with its safety model
//     (checkpoint → verify → revert-on-red, bounded fixes, unknown kinds escalate).
import React, { useCallback, useEffect, useState } from "react";
import {
  getSupervisorStatus,
  getSentinelReports,
  runSentinelPass,
  getSentinelSignals,
} from "@/lib/supervisor";
import type {
  LoopStatus,
  SentinelReports,
  SentinelRunReport,
  SentinelSignals,
  SupervisorStatus,
} from "@/lib/supervisor";
import { EmptyState, ErrorBox, Notice, Btn, Badge, SkeletonList } from "@/components/ui";
import {
  DataTablePage,
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import type { DataColumn } from "@/components/patterns";
import { errMsg } from "@/lib/http";
import { RefreshCw, Play, ShieldAlert, Radar } from "lucide-react";

type Tone = "green" | "amber" | "gray" | "blue" | "red" | "purple" | "cyan" | "indigo";

/** Tone per observed condition. Unknown values render neutral gray — never green. */
function loopTone(loop: LoopStatus): Tone {
  if (loop.parked) return "red";
  if (loop.failures > 0) return "amber";
  if (loop.running) return "blue";
  if (!loop.enabled) return "gray";
  return "green";
}

function fmtEpoch(sec: number | null): string {
  if (sec === null) return "never";
  return stampOr(sec * 1000) ?? "never";
}

/**
 * A loop's last-pass duration.
 *
 * `null` means the server sent no `last_duration`, which is not a pass that
 * took zero seconds. The old `—` sat in a `Duration` column and read as both
 * at once. "not measured" is the honest cell, and it pairs with the
 * `never` / `no passes recorded yet` wording in the same row, so the three
 * readings stay distinguishable.
 */
function fmtDuration(sec: number | null): string {
  if (sec === null) return "not measured";
  if (sec < 1) return `${Math.round(sec * 1000)} ms`;
  return `${sec.toFixed(2)} s`;
}

/* ══ Page shell ═════════════════════════════════════════════════════════ */

/** The page's real domains; every tab is one `role="tabpanel"` below. */
type SupervisorTab = "loops" | "sentinel" | "history" | "signals";

const TAB_LABELS: Record<SupervisorTab, string> = {
  loops: "Loops",
  sentinel: "Sentinel",
  history: "Pass history",
  signals: "Signals",
};

const TAB_IDS: SupervisorTab[] = ["loops", "sentinel", "history", "signals"];

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * Every panel stays mounted and is only hidden when inactive: each panel owns
 * an independent read that must fire on page open exactly as it always has,
 * and in-progress state (a repair-mode toggle, a loaded signal list, a pass
 * error) must survive a tab switch.
 */
function SupervisorTabPanel({
  id,
  active,
  children,
}: {
  id: SupervisorTab;
  active: boolean;
  children: React.ReactNode;
}) {
  return (
    <div
      role="tabpanel"
      hidden={!active}
      aria-label={TAB_LABELS[id]}
      tabIndex={0}
      className="space-y-4 focus-visible:outline-none"
    >
      {children}
    </div>
  );
}

export function SupervisorSection() {
  const [tab, setTab] = useState<SupervisorTab>("loops");
  const [refreshKey, setRefreshKey] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);

  const { flash } = useNoticeTimer(setNotice, 8000);

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = TAB_IDS.find((candidate) => candidate === id);
    if (next) setTab(next);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Supervisor"
          description="Live autonomy loop counters and the Sentinel repair loop — every value below is measured by the gateway, never simulated."
          actions={
            <Btn variant="ghost" onClick={() => setRefreshKey((k) => k + 1)}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Supervisor domains"
              items={TAB_IDS.map((id) => ({ id, label: TAB_LABELS[id] }))}
              value={tab}
              onChange={selectTab}
            />
          }
        />

        {notice && <Notice message={notice} />}

        <SupervisorTabPanel id="loops" active={tab === "loops"}>
          <StatusPanel refreshKey={refreshKey} />
        </SupervisorTabPanel>
        <SupervisorTabPanel id="sentinel" active={tab === "sentinel"}>
          <RunPanel onNotice={flash} onRan={() => setRefreshKey((k) => k + 1)} />
        </SupervisorTabPanel>
        <SupervisorTabPanel id="history" active={tab === "history"}>
          <HistoryPanel refreshKey={refreshKey} />
        </SupervisorTabPanel>
        <SupervisorTabPanel id="signals" active={tab === "signals"}>
          <SignalsPanel />
        </SupervisorTabPanel>
      </div>
    </div>
  );
}

/* ══ Supervisor status ═════════════════════════════════════════════ */

function StatusPanel(props: { refreshKey: number }) {
  const [status, setStatus] = useState<SupervisorStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setStatus(await getSupervisorStatus());
      setError(null);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, props.refreshKey]);

  const loopColumns: DataColumn<LoopStatus>[] = [
    {
      id: "loop",
      header: "Loop",
      cell: (loop) => (
        <div>
          <div className="font-semibold">{loop.loop_id}</div>
          <div className="text-agent-ink-tertiary">{loop.description}</div>
          {loop.config_enabled !== null && (
            <div className="text-agent-ink-tertiary">
              config: {loop.config_enabled ? "enabled" : "disabled"} · interval{" "}
              {fmtDuration(loop.interval_seconds)}
              {loop.jitter_seconds !== null ? ` + jitter ${loop.jitter_seconds}s` : ""}
            </div>
          )}
        </div>
      ),
    },
    {
      id: "state",
      header: "State",
      cell: (loop) => (
        <div className="flex flex-col gap-1">
          <Badge tone={loopTone(loop)}>
            {!loop.enabled
              ? "disabled"
              : loop.parked
                ? "parked"
                : loop.running
                  ? "running"
                  : "enabled"}
          </Badge>
          {!loop.enabled && (
            <span className="text-agent-ink-tertiary">disabled — enable in autonomy config</span>
          )}
          {loop.enabled && !loop.task_alive && !loop.parked && (
            <span className="text-agent-ink-tertiary">no supervisor task alive</span>
          )}
          {loop.parked && loop.park_reason && (
            <span className="text-agent-ink-tertiary">parked: {loop.park_reason}</span>
          )}
        </div>
      ),
    },
    {
      id: "runs",
      header: "Runs",
      cell: (loop) => <span className="tabular-nums">{loop.runs}</span>,
    },
    {
      id: "failures",
      header: "Failures",
      cell: (loop) => <span className="tabular-nums">{loop.failures}</span>,
    },
    {
      id: "last-run",
      header: "Last run",
      cell: (loop) => fmtEpoch(loop.last_run_at),
    },
    {
      id: "duration",
      header: "Duration",
      cell: (loop) => fmtDuration(loop.last_duration_seconds),
    },
    {
      id: "last-result",
      header: "Last result",
      cell: (loop) =>
        loop.last_error ? (
          <span className="text-agent-status-error">{loop.last_error}</span>
        ) : loop.last_summary ? (
          <span>{loop.last_summary}</span>
        ) : (
          <span className="text-agent-ink-tertiary">no passes recorded yet</span>
        ),
    },
  ];

  return (
    <StateBoundary
      loading={loading && !status}
      error={error && !status ? `Autonomy status unavailable: ${error}` : null}
      onRetry={load}
      skeleton={<SkeletonList rows={4} />}
    >
      {status ? (
        <div className="space-y-4">
          {error && (
            <ErrorBox message={`Autonomy status could not be refreshed: ${error}`} onRetry={load} />
          )}
          <SettingsCard
            title="Supervisor state"
            description="GET /api/autonomy/status, exactly as the gateway reported it: the supervisor's own switch, the request-time autonomy config, and any notes attached to the answer."
          >
            <div className="space-y-3 py-3">
              <div className="flex flex-wrap items-center gap-2 text-xs">
                <Badge tone={status.supervisor_enabled === true ? "green" : "gray"}>
                  {status.supervisor_enabled === null
                    ? "supervisor not reported"
                    : `supervisor ${status.supervisor_enabled ? "enabled" : "disabled"}`}
                </Badge>
                <Badge
                  tone={
                    !status.config.reported
                      ? "gray"
                      : status.config.available
                        ? status.config.autonomy_enabled
                          ? "blue"
                          : "gray"
                        : "amber"
                  }
                >
                  {!status.config.reported
                    ? "config not reported"
                    : status.config.available
                      ? `config autonomy ${
                          status.config.autonomy_enabled === null
                            ? "not reported"
                            : status.config.autonomy_enabled
                              ? "on"
                              : "off"
                        }`
                      : "config unavailable"}
                </Badge>
                {status.config.available && status.config.bus_enabled !== null && (
                  <Badge tone={status.config.bus_enabled ? "blue" : "gray"}>
                    event bus {status.config.bus_enabled ? "on" : "off"}
                  </Badge>
                )}
                <span className="text-agent-ink-secondary">
                  {status.supervisor_enabled === null
                    ? "start not reported"
                    : `started ${fmtEpoch(status.started_at)}`}
                </span>
              </div>

              {!status.config.reported ? (
                <Notice message="The server did not report an autonomy config block; the badges above are not a measurement." />
              ) : (
                !status.config.available && (
                  <Notice
                    message={`Request-time config could not be read — ${
                      status.config.error ?? "no reason given"
                    }`}
                  />
                )
              )}
              {status.notes.map((n) => (
                <p key={n} className="text-xs text-agent-ink-secondary">
                  {n}
                </p>
              ))}
            </div>
          </SettingsCard>

          <DataTablePage
            caption={`Autonomy loops (${status.loops.length})`}
            columns={loopColumns}
            rows={status.loops}
            rowKey={(loop) => loop.loop_id}
            empty={
              status.supervisor_enabled === null ? (
                <EmptyState
                  title="No loop status was reported"
                  hint="The server did not send a supervisor block; this is not a claim that no loops exist."
                />
              ) : (
                <EmptyState
                  title="No loops registered"
                  hint="The supervisor singleton registered no loops in this process."
                />
              )
            }
          />
        </div>
      ) : null}
    </StateBoundary>
  );
}

/* ══ Sentinel pass ═════════════════════════════════════════════════ */

function RunPanel(props: { onNotice: (m: string) => void; onRan: () => void }) {
  const [running, setRunning] = useState(false);
  const [runError, setRunError] = useState<string | null>(null);
  const [autoHeal, setAutoHeal] = useState(false);

  const runPass = async () => {
    setRunning(true);
    setRunError(null);
    try {
      const report: SentinelRunReport = await runSentinelPass(autoHeal);
      props.onNotice(
        `Sentinel pass finished: ${report.summary || "no summary returned"}` +
          (report.errors.length ? ` — ${report.errors.length} error(s)` : ""),
      );
      props.onRan();
    } catch (e) {
      setRunError(errMsg(e));
    } finally {
      setRunning(false);
    }
  };

  return (
    <SettingsCard
      title="Sentinel pass"
      description="One real pass on the gateway. Observing is the default; a repair pass is opt-in per click, and the button always names which one it will run."
      footer={
        <div className="flex flex-wrap items-center gap-2">
          <Btn
            disabled={running}
            onClick={runPass}
            ariaLabel="Run pass: POST /api/autonomy/sentinel/run (asyncio.to_thread; the pass is journaled at the same choke point the supervisor uses)"
          >
            <Play className="size-3.5" /> {running ? "Running…" : autoHeal ? "Run repair pass" : "Run observe pass"}
          </Btn>
        </div>
      }
    >
      <SettingsRow label="auto-heal" description="off by default — observe-only">
        <input
          type="checkbox"
          checked={autoHeal}
          onChange={(e) => setAutoHeal(e.target.checked)}
          className="size-3.5"
          aria-label="auto-heal"
        />
      </SettingsRow>
      <div className="space-y-3 py-3">
        <p className="text-xs text-agent-ink-secondary">
          Safety model: a repair pass checkpoints, applies a bounded set of verified fixes (5 per run),
          re-runs verification and reverts anything that comes back red; an unknown signal kind is
          escalated, never guessed at.
        </p>
        {runError && (
          <ErrorBox message={`Sentinel pass failed: ${runError}`} onRetry={() => setRunError(null)} />
        )}
      </div>
    </SettingsCard>
  );
}

/* ══ Durable pass history ══════════════════════════════════════════ */

function HistoryPanel(props: { refreshKey: number }) {
  const [reports, setReports] = useState<SentinelReports | null>(null);
  const [historyError, setHistoryError] = useState<string | null>(null);

  const loadHistory = useCallback(async () => {
    try {
      setReports(await getSentinelReports());
      setHistoryError(null);
    } catch (e) {
      // Fail closed: the gateway answers 500 with the journal path + line for a
      // corrupt store. Show that reason — never an empty "no passes" view.
      setHistoryError(errMsg(e));
    }
  }, []);

  useEffect(() => {
    void loadHistory();
  }, [loadHistory, props.refreshKey]);

  return (
    <SettingsCard
      title="Pass history (durable journal)"
      description="GET /api/autonomy/sentinel/reports, newest first. Each entry keeps its counts, its summary and its per-outcome detail; an unreadable journal is an error with the server's reason, never an empty history."
    >
      <div className="space-y-3 py-3">
        <StateBoundary
          loading={!historyError && reports === null}
          error={historyError ? `Sentinel report journal unreadable: ${historyError}` : null}
          onRetry={loadHistory}
          skeleton={<SkeletonList rows={2} />}
          empty={!historyError && reports !== null && reports.reports.length === 0}
          emptyState={
            <EmptyState
              title="No passes recorded yet"
              hint="The journal is empty. Run an observe pass from the Sentinel tab, or enable the sentinel loop in autonomy config — whatever the engine really records will appear here verbatim."
            />
          }
        >
          {reports !== null && reports.reports.length > 0 ? (
            <div className="space-y-2">
              <p className="text-xs text-agent-ink-secondary">
                {reports.total} pass(es) on disk
                {reports.cap !== null ? ` · showing newest ${reports.reports.length}` : ""} ·{" "}
                {reports.source}
              </p>
              <div className="overflow-x-auto">
                <table className="w-full border-collapse text-left text-xs">
                  <caption className="sr-only">Sentinel pass history, newest first</caption>
                  <thead className="text-agent-ink-tertiary">
                    <tr>
                      <th scope="col" className="py-1 pr-3">Recorded</th>
                      <th scope="col" className="py-1 pr-3">Trigger</th>
                      <th scope="col" className="py-1 pr-3">Scanned</th>
                      <th scope="col" className="py-1 pr-3">Fixed</th>
                      <th scope="col" className="py-1 pr-3">Reverted</th>
                      <th scope="col" className="py-1 pr-3">Escalated</th>
                      <th scope="col" className="py-1 pr-3">Duration</th>
                      <th scope="col" className="py-1 pr-3">Errors</th>
                    </tr>
                  </thead>
                  <tbody>
                    {[...reports.reports].reverse().map((entry, index) => (
                      <React.Fragment key={`${entry.recorded_at || "report"}-${index}`}>
                        <tr className="border-t border-agent-line-subtle align-top">
                          <td className="py-1.5 pr-3">{entry.recorded_at}</td>
                          <td className="py-1.5 pr-3">
                            {/* The server omitted the trigger. "not reported" says
                                that; a bare dash claimed nothing and looked like a
                                value the operator could sort on. */}
                            {entry.trigger ?? "not reported"}
                            {entry.auto_heal !== null && (
                              <Badge tone={entry.auto_heal ? "amber" : "gray"}>
                                {entry.auto_heal ? "repair" : "observe"}
                              </Badge>
                            )}
                          </td>
                          <td className="py-1.5 pr-3 tabular-nums">{entry.report.scanned}</td>
                          <td className="py-1.5 pr-3 tabular-nums">{entry.report.fixed}</td>
                          <td className="py-1.5 pr-3 tabular-nums">{entry.report.reverted}</td>
                          <td className="py-1.5 pr-3 tabular-nums">{entry.report.escalated}</td>
                          <td className="py-1.5 pr-3">{fmtDuration(entry.report.duration_s)}</td>
                          <td className="py-1.5 pr-3">
                            {entry.report.errors.length === 0 ? (
                              <span className="text-agent-ink-tertiary">none</span>
                            ) : (
                              <ul className="list-disc pl-4">
                                {entry.report.errors.map((e, i) => (
                                  <li key={i} className="text-agent-status-error">
                                    {e}
                                  </li>
                                ))}
                              </ul>
                            )}
                          </td>
                        </tr>
                        {/* Full detail: the pass summary plus one row per observed
                            outcome. The counts above say how many; only the outcomes
                            say what was seen and what happened to it. */}
                        <tr className="border-t border-agent-line-subtle/60">
                          <td colSpan={8} className="py-1.5 pr-3">
                            {entry.report.summary ? (
                              <p className="text-xs">{entry.report.summary}</p>
                            ) : (
                              <p className="text-xs text-agent-ink-tertiary">
                                The pass recorded no summary.
                              </p>
                            )}
                            {entry.report.outcomes.length === 0 ? (
                              <p className="text-xs text-agent-ink-tertiary">
                                No per-outcome detail recorded — the counts above are the whole record.
                              </p>
                            ) : (
                              <details className="mt-1">
                                <summary className="cursor-pointer text-xs text-agent-ink-tertiary">
                                  {entry.report.outcomes.length} outcome(s): what was seen and what happened
                                </summary>
                                <ul className="mt-1 space-y-1">
                                  {entry.report.outcomes.map((o, i) => {
                                    const status = typeof o.status === "string" ? o.status : null;
                                    const kind = typeof o.kind === "string" ? o.kind : null;
                                    const stage = typeof o.stage === "string" ? o.stage : null;
                                    const detail = typeof o.detail === "string" ? o.detail : null;
                                    const fingerprint = typeof o.fingerprint === "string" ? o.fingerprint : null;
                                    const verify =
                                      o.verify === null || o.verify === undefined
                                        ? null
                                        : typeof o.verify === "string"
                                          ? o.verify
                                          : JSON.stringify(o.verify);
                                    const commit =
                                      o.commit === null || o.commit === undefined
                                        ? null
                                        : typeof o.commit === "string"
                                          ? o.commit
                                          : JSON.stringify(o.commit);
                                    return (
                                      <li
                                        key={`${fingerprint ?? "outcome"}-${i}`}
                                        className="rounded-lg border border-agent-line-subtle px-2 py-1.5 text-xs"
                                      >
                                        <div className="flex flex-wrap items-center gap-2">
                                          <Badge
                                            tone={
                                              status === "fixed"
                                                ? "green"
                                                : status === "escalated"
                                                  ? "amber"
                                                  : status === "failed" || status === "error"
                                                    ? "red"
                                                    : "gray"
                                            }
                                          >
                                            {status ?? "status not reported"}
                                          </Badge>
                                          {kind && <span className="font-semibold">{kind}</span>}
                                          {stage && (
                                            <span className="text-agent-ink-tertiary">stage: {stage}</span>
                                          )}
                                          {fingerprint && (
                                            <span className="font-mono text-agent-ink-tertiary">{fingerprint}</span>
                                          )}
                                        </div>
                                        {detail ? (
                                          <p className="mt-0.5">{detail}</p>
                                        ) : (
                                          <p className="mt-0.5 text-agent-ink-tertiary">
                                            No detail recorded for this outcome.
                                          </p>
                                        )}
                                        {(verify !== null || commit !== null) && (
                                          <p className="mt-0.5 font-mono text-agent-ink-tertiary">
                                            {verify !== null && <span>verify: {verify || "—"} </span>}
                                            {commit !== null && <span>commit: {commit || "—"}</span>}
                                          </p>
                                        )}
                                      </li>
                                    );
                                  })}
                                </ul>
                              </details>
                            )}
                          </td>
                        </tr>
                      </React.Fragment>
                    ))}
                  </tbody>
                </table>
              </div>
              <ul className="space-y-0.5 text-xs text-agent-ink-tertiary">
                {reports.disclosures.map((d) => (
                  <li key={d}>{d}</li>
                ))}
              </ul>
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/* ══ Observe-only signals ══════════════════════════════════════════ */

function SignalsPanel() {
  const [signals, setSignals] = useState<SentinelSignals | null>(null);
  const [signalsError, setSignalsError] = useState<string | null>(null);
  const [loadingSignals, setLoadingSignals] = useState(false);

  const observeSignals = async () => {
    setLoadingSignals(true);
    try {
      setSignals(await getSentinelSignals());
      setSignalsError(null);
    } catch (e) {
      setSignalsError(errMsg(e));
    } finally {
      setLoadingSignals(false);
    }
  };

  return (
    <SettingsCard
      title="Signal collection"
      description="GET /api/autonomy/sentinel/signals is observe-only: it collects what the configured sources report and fixes nothing."
      footer={
        <div className="flex flex-wrap items-center gap-2">
          <Btn variant="ghost" disabled={loadingSignals} onClick={observeSignals}>
            <Radar className="size-3.5" /> Observe signals
          </Btn>
        </div>
      }
    >
      <div className="space-y-3 py-3">
        {signalsError && (
          <ErrorBox message={`Signal collection failed: ${signalsError}`} onRetry={observeSignals} />
        )}
        {signals && (
          <div className="space-y-1.5">
            <div className="flex flex-wrap items-center gap-2 text-xs font-semibold text-agent-ink-secondary">
              <ShieldAlert className="size-3.5" /> Observed signals ({signals.count})
              <Badge tone={signals.observe_only && !signals.fixes_applied ? "blue" : "amber"}>
                {signals.observe_only && !signals.fixes_applied ? "observe-only" : "check the report"}
              </Badge>
            </div>
            <p className="text-xs text-agent-ink-secondary">{signals.note}</p>
            {signals.signals.length === 0 ? (
              <EmptyState
                title="No signals observed"
                hint="The configured sources produced nothing on this pass — that is a measurement, not a success claim."
              />
            ) : (
              <ul className="space-y-1 text-xs">
                {signals.signals.map((s) => (
                  <li key={s.fingerprint} className="rounded-lg border border-agent-line-subtle px-2 py-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge
                        tone={s.severity === "critical" ? "red" : s.severity === "high" ? "amber" : "gray"}
                      >
                        {s.severity}
                      </Badge>
                      <span className="font-semibold">{s.kind}</span>
                      <span className="text-agent-ink-tertiary">{s.source}</span>
                      <span className="text-agent-ink-tertiary">{s.detected_at}</span>
                    </div>
                    <div>{s.message}</div>
                    <div className="text-agent-ink-tertiary">fingerprint {s.fingerprint}</div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </div>
    </SettingsCard>
  );
}
