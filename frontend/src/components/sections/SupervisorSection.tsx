"use client";
import { useNoticeTimer } from "@/lib/use-notice";
import { stampOr } from "@/lib/time";

// SupervisorSection — the Sentinel autonomy plane as the gateway really reports it.
//
// Every value on this page comes from the Rust routes in
// crates/hosts/phoenix-api-parity-ext/src/autonomy.rs:
//   GET  /api/autonomy/status           — sentinel state, last run, signal/escalation counts
//   GET  /api/autonomy/sentinel/reports — sentinel_report ledger records
//   POST /api/autonomy/sentinel/run     — one real pass; returns the report record
//   GET  /api/autonomy/sentinel/signals — sentinel_signal ledger records
//
// Honesty rules enforced on this page:
//   * A count the server did not send reads "not reported", never 0.
//   * No pass recorded reads "no pass recorded", never a zero-signal run.
//   * Report and signal rows are read from each record's `body`; the flat
//     wrapper carries no counts of its own.
//   * Reading the signal list fixes nothing, and the page never says it did.
import React, { useCallback, useEffect, useId, useState } from "react";
import {
  getSupervisorStatus,
  getSentinelReports,
  runSentinelPass,
  getSentinelSignals,
} from "@/lib/supervisor";
import type {
  SentinelReport,
  SentinelReports,
  SentinelSignals,
  SupervisorStatus,
} from "@/lib/supervisor";
import { EmptyState, ErrorBox, Notice, Btn, Badge, SkeletonList } from "@/components/ui";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
  pageTabIds,
} from "@/components/patterns";
import { errMsg } from "@/lib/http";
import { RefreshCw, Play, ShieldAlert, Radar } from "lucide-react";

type Tone = "green" | "amber" | "gray" | "blue" | "red" | "purple" | "cyan" | "indigo";

/** A count the server did not report is unknown, never zero. */
function fmtCount(value: number | null): string {
  return value === null ? "not reported" : String(value);
}

function fmtEpoch(sec: number | null): string {
  if (sec === null) return "never";
  return stampOr(sec * 1000) ?? "never";
}

/** An ISO timestamp (the Rust routes) or epoch seconds (older payloads). */
function fmtMoment(value: string | number | null): string {
  if (value === null) return "not reported";
  if (typeof value === "number") return fmtEpoch(value);
  return stampOr(value) ?? value;
}

function severityTone(severity: string | null): Tone {
  if (severity === "critical") return "red";
  if (severity === "high") return "amber";
  if (severity === "medium") return "blue";
  return "gray";
}

/** One labelled figure. The child is the honesty note for an absent value. */
function Metric({ label, value, children }: { label: string; value?: React.ReactNode; children?: React.ReactNode }) {
  return (
    <div className="rounded-xl border border-agent-line-subtle bg-agent-surface px-3 py-2">
      <div className="text-xs uppercase tracking-wide text-agent-ink-tertiary">{label}</div>
      <div className="text-[15px] font-semibold tabular-nums">{value}</div>
      {children}
    </div>
  );
}

/* ══ Page shell ═════════════════════════════════════════════════════════ */

/** The page's real domains; every tab is one `role="tabpanel"` below. */
type SupervisorTab = "loops" | "sentinel" | "history" | "signals";

const TAB_LABELS: Record<SupervisorTab, string> = {
  loops: "Status",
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
function SupervisorTabPanel(props: {
  id: SupervisorTab;
  active: boolean;
  baseId: string;
  children: React.ReactNode;
}) {
  const ids = pageTabIds(props.baseId, props.id);
  return (
    <div
      role="tabpanel"
      id={ids.panel}
      aria-labelledby={ids.tab}
      hidden={!props.active}
      className="space-y-4 focus-visible:outline-none"
    >
      {props.children}
    </div>
  );
}

export function SupervisorSection() {
  const [tab, setTab] = useState<SupervisorTab>("loops");
  const [refreshKey, setRefreshKey] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();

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
          description="The Sentinel autonomy plane as the gateway measured it: sentinel state, signal and escalation counts, and the passes on disk."
          actions={
            <Btn variant="ghost" onClick={() => setRefreshKey((k) => k + 1)}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              id={tabsBaseId}
              aria-label="Supervisor domains"
              items={TAB_IDS.map((id) => ({ id, label: TAB_LABELS[id] }))}
              value={tab}
              onChange={selectTab}
              getPanelId={(tabId) => pageTabIds(tabsBaseId, tabId).panel}
            />
          }
        />

        {notice && <Notice message={notice} />}

        <SupervisorTabPanel id="loops" active={tab === "loops"} baseId={tabsBaseId}>
          <StatusPanel refreshKey={refreshKey} />
        </SupervisorTabPanel>
        <SupervisorTabPanel id="sentinel" active={tab === "sentinel"} baseId={tabsBaseId}>
          <RunPanel onNotice={flash} onRan={() => setRefreshKey((k) => k + 1)} />
        </SupervisorTabPanel>
        <SupervisorTabPanel id="history" active={tab === "history"} baseId={tabsBaseId}>
          <HistoryPanel refreshKey={refreshKey} />
        </SupervisorTabPanel>
        <SupervisorTabPanel id="signals" active={tab === "signals"} baseId={tabsBaseId}>
          <SignalsPanel />
        </SupervisorTabPanel>
      </div>
    </div>
  );
}

/* ══ Sentinel status ═════════════════════════════════════════════ */

function StatusPanel(_props: { refreshKey: number }) {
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
    // External read: the loader updates state only after the gateway answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  return (
    <StateBoundary
      loading={loading && !status}
      error={error && !status ? `Autonomy status unavailable: ${error}` : null}
      onRetry={() => void load()}
      skeleton={<SkeletonList rows={3} />}
    >
      {status ? (
        <div className="space-y-4">
          {error && (
            <ErrorBox message={`Autonomy status could not be refreshed: ${error}`} onRetry={() => void load()} />
          )}
          <SettingsCard
            title="Sentinel state"
            description="GET /api/autonomy/status, exactly as the gateway reported it: the sentinel's own state, the newest recorded pass, and the ledger counts."
          >
            <div className="grid gap-2 py-3 md:grid-cols-4">
              <Metric label="Sentinel">
                <Badge tone={status.sentinel === null ? "gray" : "blue"}>
                  {status.sentinel ?? "not reported"}
                </Badge>
              </Metric>
              <Metric label="Signals">{fmtCount(status.signals_total)}</Metric>
              <Metric label="Escalations">{fmtCount(status.escalations_total)}</Metric>
              <Metric label="Open escalations">{fmtCount(status.escalations_open)}</Metric>
            </div>
            <div className="pb-3 text-xs text-agent-ink-secondary">
              {status.last_run === null ? (
                <p>No Sentinel pass has been recorded yet.</p>
              ) : (
                <p>
                  Last pass <span className="font-mono">{status.last_run.id ?? "id not reported"}</span>{" "}
                  at {fmtMoment(status.last_run.at)}: {fmtCount(status.last_run.signals)} signal(s).
                </p>
              )}
            </div>
          </SettingsCard>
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
      const report: SentinelReport = await runSentinelPass(autoHeal);
      props.onNotice(
        `Sentinel pass finished: ${fmtCount(report.signals)} signal(s), ${fmtCount(report.escalations)} escalation(s)`,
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
      description="One real pass on the gateway. The button names which mode it will request."
      footer={
        <div className="flex flex-wrap items-center gap-2">
          <Btn
            disabled={running}
            onClick={() => void runPass()}
            ariaLabel="Run pass: POST /api/autonomy/sentinel/run"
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

function HistoryPanel(_props: { refreshKey: number }) {
  const [reports, setReports] = useState<SentinelReports | null>(null);
  const [historyError, setHistoryError] = useState<string | null>(null);

  const loadHistory = useCallback(async () => {
    try {
      setReports(await getSentinelReports());
      setHistoryError(null);
    } catch (e) {
      setHistoryError(errMsg(e));
    }
  }, []);

  useEffect(() => {
    // External read: the loader updates state only after the ledger answers.
    void (async () => {
      await loadHistory();
    })();
  }, [loadHistory]);

  return (
    <SettingsCard
      title="Pass history (durable ledger)"
      description="GET /api/autonomy/sentinel/reports. Each row is one sentinel_report record: its counts, the kinds it saw and which sources it checked. A failed read is an error with the server's reason, never an empty history."
    >
      <div className="space-y-3 py-3">
        <StateBoundary
          loading={!historyError && reports === null}
          error={historyError ? `Sentinel report ledger unreadable: ${historyError}` : null}
          onRetry={() => void loadHistory()}
          skeleton={<SkeletonList rows={2} />}
          empty={!historyError && reports !== null && reports.count === 0}
          emptyState={
            <EmptyState
              title="No passes recorded yet"
              hint="The ledger holds no sentinel_report record. Run a pass from the Sentinel tab; whatever the engine really records will appear here verbatim."
            />
          }
        >
          {reports !== null && reports.count > 0 ? (
            <div className="space-y-2">
              <p className="text-xs text-agent-ink-secondary">
                {reports.count} report(s) on disk · showing {reports.reports.length}
              </p>
              <div className="overflow-x-auto">
                <table className="w-full border-collapse text-left text-xs">
                  <caption className="sr-only">Sentinel pass history</caption>
                  <thead className="text-agent-ink-tertiary">
                    <tr>
                      <th scope="col" className="py-1 pr-3">Recorded</th>
                      <th scope="col" className="py-1 pr-3">State</th>
                      <th scope="col" className="py-1 pr-3">Finished</th>
                      <th scope="col" className="py-1 pr-3">Signals</th>
                      <th scope="col" className="py-1 pr-3">Escalations</th>
                      <th scope="col" className="py-1 pr-3">By kind</th>
                      <th scope="col" className="py-1 pr-3">Checked</th>
                    </tr>
                  </thead>
                  <tbody>
                    {reports.reports.map((entry) => (
                      <React.Fragment key={entry.id ?? `${entry.recorded_at ?? ""}-${entry.state ?? ""}`}>
                        <tr className="border-t border-agent-line-subtle align-top">
                          <td className="py-1.5 pr-3">{fmtMoment(entry.recorded_at)}</td>
                          <td className="py-1.5 pr-3">
                            <Badge tone={entry.state === "completed" ? "green" : "gray"}>
                              {entry.state ?? "not reported"}
                            </Badge>
                          </td>
                          <td className="py-1.5 pr-3">{fmtMoment(entry.finished_at)}</td>
                          <td className="py-1.5 pr-3 tabular-nums">{fmtCount(entry.signals)}</td>
                          <td className="py-1.5 pr-3 tabular-nums">{fmtCount(entry.escalations)}</td>
                          <td className="py-1.5 pr-3">
                            {Object.keys(entry.by_kind).length === 0 ? (
                              <span className="text-agent-ink-tertiary">none reported</span>
                            ) : (
                              <ul className="list-disc pl-4">
                                {Object.entries(entry.by_kind).map(([kind, count]) => (
                                  <li key={kind}>
                                    {kind}: {count}
                                  </li>
                                ))}
                              </ul>
                            )}
                          </td>
                          <td className="py-1.5 pr-3" aria-label="Checked">
                            <div className="flex flex-col gap-0.5">
                              <span>
                                scheduled jobs:{" "}
                                {entry.checked.scheduled_jobs === null
                                  ? "not reported"
                                  : entry.checked.scheduled_jobs
                                    ? "checked"
                                    : "unavailable"}
                              </span>
                              <span>
                                peer repository:{" "}
                                {entry.checked.peer_repository === null
                                  ? "not reported"
                                  : entry.checked.peer_repository
                                    ? "checked"
                                    : "unavailable"}
                              </span>
                            </div>
                          </td>
                        </tr>
                        {(entry.signal_ids.length > 0 || entry.escalation_ids.length > 0) && (
                          <tr className="border-t border-agent-line-subtle/60">
                            <td colSpan={7} className="py-1.5 pr-3 text-agent-ink-tertiary">
                              {entry.signal_ids.length > 0 && (
                                <span className="font-mono">signals: {entry.signal_ids.join(", ")} </span>
                              )}
                              {entry.escalation_ids.length > 0 && (
                                <span className="font-mono">escalations: {entry.escalation_ids.join(", ")}</span>
                              )}
                            </td>
                          </tr>
                        )}
                      </React.Fragment>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/* ══ Persisted signals ═════════════════════════════════════════════ */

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
      title="Stored signals"
      description="GET /api/autonomy/sentinel/signals lists the sentinel_signal records persisted by earlier passes. Reading this list fixes nothing."
      footer={
        <div className="flex flex-wrap items-center gap-2">
          <Btn variant="ghost" disabled={loadingSignals} onClick={() => void observeSignals()}>
            <Radar className="size-3.5" /> Read signals
          </Btn>
        </div>
      }
    >
      <div className="space-y-3 py-3">
        {signalsError && (
          <ErrorBox message={`Signal read failed: ${signalsError}`} onRetry={() => void observeSignals()} />
        )}
        {signals && (
          <div className="space-y-1.5">
            <div className="flex flex-wrap items-center gap-2 text-xs font-semibold text-agent-ink-secondary">
              <ShieldAlert className="size-3.5" /> Stored signals ({signals.count})
            </div>
            {signals.signals.length === 0 ? (
              <EmptyState
                title="No signals stored"
                hint="No Sentinel pass has persisted a signal yet. That is not proof the system is healthy."
              />
            ) : (
              <ul className="space-y-1 text-xs">
                {signals.signals.map((s) => (
                  <li
                    key={s.id ?? `${s.kind ?? "signal"}-${s.severity ?? ""}`}
                    className="rounded-lg border border-agent-line-subtle px-2 py-1.5"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge tone={severityTone(s.severity)}>{s.severity ?? "severity not reported"}</Badge>
                      <span className="font-semibold">{s.kind ?? "kind not reported"}</span>
                      {s.state && <Badge tone="gray">{s.state}</Badge>}
                      <span className="text-agent-ink-tertiary">{s.subject ?? "subject not reported"}</span>
                      <span className="text-agent-ink-tertiary">{fmtMoment(s.at)}</span>
                    </div>
                    <div>{s.detail ?? "No detail recorded for this signal."}</div>
                    <div className="text-agent-ink-tertiary font-mono">
                      {s.id ?? "id not reported"}
                      {s.report_id ? ` · report ${s.report_id}` : ""}
                    </div>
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
