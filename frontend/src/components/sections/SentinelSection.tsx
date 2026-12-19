"use client";
import { useNoticeTimer } from "@/lib/use-notice";

// SentinelSection — the Sentinel plane, finally readable: what it observed,
// and what a human still has to decide. It repairs nothing.
//
// Every number on this page comes from the Sentinel routes in the Rust host
// (crates/hosts/phoenix-api-parity-ext/src/autonomy.rs, prefix /api/autonomy):
//
//   GET  /sentinel/analytics            — signals by kind/severity + handoff states
//   GET  /sentinel/kinds               — the declared fault kinds + their detail
//   GET  /sentinel/escalations         — human handoffs (ledger records)
//   GET  /sentinel/reports             — the pass ledger records
//   GET  /sentinel/signals             — the signal ledger records
//   POST /sentinel/run                 — one observe-only pass (auto_heal=false;
//                                        the server refuses true with 422)
//   POST /sentinel/escalations/{id}/acknowledge | /resolve  — admin decisions
//
// The ground rules this page is built on:
//
//  1. **Six independent reads, six independent failures.** Each panel owns its
//     read, so an unreadable ledger blanks exactly one panel and names which
//     read it was. A single shared read would let one 500 present itself as a
//     whole empty plane.
//  2. **A word is only attached to the counters that earned it.** The health
//     badge renders `analyticsHealthView`, which returns its reason beside its
//     label; a state or severity word renders through its tone table. Neither
//     can carry the other's claim.
//  3. **Nothing is painted from a click.** A decision posts, then the list is
//     re-read; a refused action leaves the row exactly where it was with the
//     server's own sentence under it.
//  4. **A ledger record is read as a record.** Id, state and body come from
//     `{ id, state, body }`, never from a flat shape the route stopped sending.
import type React from "react";
import { useCallback, useEffect, useId, useState } from "react";
import {
  acknowledgeSentinelEscalation,
  analyticsHealthView,
  failureText,
  getSentinelAnalytics,
  getSentinelEscalations,
  getSentinelKinds,
  getSentinelReports,
  getSentinelSignals,
  handoffStateTone,
  kindEvidenceLine,
  resolveSentinelEscalation,
  runSentinelPass,
  severityTone,
} from "@/lib/sentinel";
import type {
  SentinelAnalytics,
  SentinelEscalation,
  SentinelEscalations,
  SentinelKinds,
  SentinelPassReport,
  SentinelReports,
  SentinelSignals,
} from "@/lib/sentinel";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Notice,
  SkeletonList,
  StatCard,
} from "@/components/ui";
import {
  DataTablePage,
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
  pageTabIds,
} from "@/components/patterns";
import { Activity, Radar, RefreshCw } from "lucide-react";

/* ══ Page shell ═════════════════════════════════════════════════════════ */

/** The page's real domains; every tab is one `role="tabpanel"` below. */
type SentinelTab = "overview" | "kinds" | "handoffs" | "passes" | "signals";

const TAB_LABELS: Record<SentinelTab, string> = {
  overview: "Overview",
  kinds: "Fault kinds",
  handoffs: "Handoffs",
  passes: "Passes",
  signals: "Signals",
};

const TAB_IDS: SentinelTab[] = ["overview", "kinds", "handoffs", "passes", "signals"];

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * Every panel stays mounted and is only hidden when inactive: each panel owns
 * an independent read that must fire on page open exactly as it always has,
 * and in-progress state (a pending handoff decision, an observed signal list)
 * must survive a tab switch.
 */
function SentinelTabPanel(props: {
  id: SentinelTab;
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

export function SentinelSection() {
  const [tab, setTab] = useState<SentinelTab>("overview");
  const [refreshKey, setRefreshKey] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();

  const { flash } = useNoticeTimer(setNotice, 9000);

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = TAB_IDS.find((candidate) => candidate === id);
    if (next) setTab(next);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Sentinel"
          description="The Sentinel plane: what it observed, and what a human still has to decide. This server runs observe-only passes — it repairs nothing. Every value below is read from the Sentinel ledger, never simulated."
          actions={
            <Btn variant="ghost" onClick={() => setRefreshKey((key) => key + 1)}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              id={tabsBaseId}
              aria-label="Sentinel domains"
              items={TAB_IDS.map((id) => ({ id, label: TAB_LABELS[id] }))}
              value={tab}
              onChange={selectTab}
              getPanelId={(tabId) => pageTabIds(tabsBaseId, tabId).panel}
            />
          }
        />

        {notice && <Notice message={notice} />}

        <SentinelTabPanel id="overview" active={tab === "overview"} baseId={tabsBaseId}>
          <AnalyticsPanel refreshKey={refreshKey} />
        </SentinelTabPanel>
        <SentinelTabPanel id="kinds" active={tab === "kinds"} baseId={tabsBaseId}>
          <KindRegistryPanel refreshKey={refreshKey} />
        </SentinelTabPanel>
        <SentinelTabPanel id="handoffs" active={tab === "handoffs"} baseId={tabsBaseId}>
          <HandoffPanel refreshKey={refreshKey} onNotice={flash} />
        </SentinelTabPanel>
        <SentinelTabPanel id="passes" active={tab === "passes"} baseId={tabsBaseId}>
          <PassControls onNotice={flash} onRan={() => setRefreshKey((key) => key + 1)} />
          <HistoryPanel refreshKey={refreshKey} />
        </SentinelTabPanel>
        <SentinelTabPanel id="signals" active={tab === "signals"} baseId={tabsBaseId}>
          <SignalsPanel />
        </SentinelTabPanel>
      </div>
    </div>
  );
}

/* ══ Aggregate readings ═════════════════════════════════════════════════ */

function AnalyticsPanel(_props: { refreshKey: number }) {
  const [analytics, setAnalytics] = useState<SentinelAnalytics | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setAnalytics(await getSentinelAnalytics());
      setError(null);
    } catch (e) {
      // An unreadable ledger is a real finding, not an empty plane.
      setError(failureText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void (async () => {
      await load();
    })();
  }, [load]);

  const highSeverity = analytics
    ? (analytics.by_severity["high"] ?? 0) + (analytics.by_severity["critical"] ?? 0)
    : 0;
  const kindEntries = analytics
    ? Object.entries(analytics.by_kind)
        .map(([kind, occurrences]) => ({ kind, occurrences }))
        .sort((a, b) => b.occurrences - a.occurrences || a.kind.localeCompare(b.kind))
    : [];
  const severityEntries = analytics
    ? Object.entries(analytics.by_severity).sort(
        (a, b) => b[1] - a[1] || a[0].localeCompare(b[0]),
      )
    : [];

  return (
    <SettingsCard
      title="Signal overview"
      description="What the Sentinel ledger holds right now: signals grouped by kind and severity, and the handoffs raised from them."
    >
      <div className="space-y-3 py-3">
        <StateBoundary
          loading={loading && !analytics}
          skeleton={<SkeletonList rows={5} />}
          error={!analytics && error ? `Sentinel analytics unavailable: ${error}` : null}
          onRetry={() => void load()}
        >
          {analytics ? (
            <div className="space-y-3">
              <HealthBadge analytics={analytics} />

              {error && <ErrorBox message={`The overview could not be refreshed: ${error}`} onRetry={() => void load()} />}

              <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                <StatCard
                  label="Signals on record"
                  value={String(analytics.signals)}
                  sub="signal records the store returned"
                />
                <StatCard
                  label="Handoffs"
                  value={String(analytics.escalations.total)}
                  sub={`${analytics.escalations.open} open · ${analytics.escalations.acknowledged} acknowledged · ${analytics.escalations.resolved} resolved`}
                />
                <StatCard
                  label="Open handoffs"
                  value={String(analytics.escalations.open)}
                  sub="escalations still waiting on a human"
                />
                <StatCard
                  label="High or critical"
                  value={String(highSeverity)}
                  sub="signals at high or critical severity"
                />
              </div>

              <KindCountTable entries={kindEntries} />

              {severityEntries.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5 text-xs">
                  <span className="font-semibold text-agent-ink-secondary">By severity:</span>
                  {severityEntries.map(([severity, count]) => (
                    <Badge key={severity} tone={severityTone(severity)}>
                      {severity}: {count}
                    </Badge>
                  ))}
                </div>
              )}
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/** The headline verdict, always with the reason that earned it beside it. */
function HealthBadge(props: { analytics: SentinelAnalytics }) {
  const { analytics } = props;
  const health = analyticsHealthView(analytics);
  return (
    <div className="flex flex-wrap items-center gap-2 text-xs">
      <Badge tone={health.tone} title={health.reason}>
        {health.label}
      </Badge>
      <span className="text-agent-ink-secondary">{health.reason}</span>
    </div>
  );
}

/** One row per kind the ledger grouped, with the count the server summed. */
function KindCountTable(props: { entries: Array<{ kind: string; occurrences: number }> }) {
  return (
    <DataTablePage
      caption={`Signal kinds (${props.entries.length} kind(s), most frequent first)`}
      rows={props.entries}
      rowKey={(entry) => entry.kind}
      columns={[
        {
          id: "kind",
          header: "Kind",
          cell: (entry) => <span className="font-semibold">{entry.kind || "unnamed"}</span>,
        },
        {
          id: "occurrences",
          header: "Signals",
          cell: (entry) => <span className="tabular-nums">{entry.occurrences}</span>,
        },
        {
          id: "evidence",
          header: "What that is",
          cell: (entry) => <span className="text-agent-ink-secondary">{kindEvidenceLine(entry)}</span>,
        },
      ]}
      empty={
        <EmptyState
          title="No signal kinds on record"
          hint="The server's by_kind grouping was empty. That is a measurement of the ledger, not a claim that nothing failed."
        />
      }
    />
  );
}

/* ══ The declared fault kinds ═══════════════════════════════════════════ */

function KindRegistryPanel(_props: { refreshKey: number }) {
  const [kinds, setKinds] = useState<SentinelKinds | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setKinds(await getSentinelKinds());
      setError(null);
    } catch (e) {
      setError(failureText(e));
    }
  }, []);

  useEffect(() => {
    void (async () => {
      await load();
    })();
  }, [load]);

  return (
    <SettingsCard
      title="Declared fault kinds"
      description="What the loop can raise, with the server's own description of each kind. The route declares kinds and meanings only; it makes no claim about which repairs are registered."
    >
      <div className="space-y-2 py-3">
        <StateBoundary
          loading={!kinds && !error}
          skeleton={<SkeletonList rows={2} />}
          error={!kinds && error ? `Fault-kind registry unavailable: ${error}` : null}
          onRetry={() => void load()}
        >
          {kinds ? (
            <div className="space-y-2">
              {error && <ErrorBox message={`The registry could not be refreshed: ${error}`} onRetry={() => void load()} />}
              <DataTablePage
                caption={`Fault-kind registry (${kinds.kinds.length} declared)`}
                rows={kinds.kinds}
                rowKey={(entry) => entry.kind}
                columns={[
                  {
                    id: "kind",
                    header: "Kind",
                    cell: (entry) => <span className="font-semibold">{entry.kind || "not reported"}</span>,
                  },
                  {
                    id: "detail",
                    header: "What it means",
                    cell: (entry) => (
                      <span className="text-agent-ink-secondary">
                        {entry.detail ?? "The server sent no detail for this kind."}
                      </span>
                    ),
                  },
                ]}
                empty={<span className="text-agent-ink-secondary">The registry declared no fault kinds.</span>}
              />
              <p className="text-xs text-agent-ink-secondary">
                Repair registration is not part of this read, so this panel does not say whether a
                repair exists for a kind. This server runs observe-only passes: a pass reports what
                it actually observed, never a repair.
              </p>
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/* ══ Human handoffs ════════════════════════════════════════════════════ */

function HandoffPanel(props: { refreshKey: number; onNotice: (message: string) => void }) {
  const [rows, setRows] = useState<SentinelEscalations | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<string | null>(null);
  const [rowError, setRowError] = useState<{ id: string; message: string } | null>(null);

  const load = useCallback(async () => {
    try {
      setRows(await getSentinelEscalations());
      setError(null);
    } catch (e) {
      // "Could not look" must never render as "nothing is waiting on a human".
      setError(failureText(e));
    }
  }, []);

  useEffect(() => {
    void (async () => {
      await load();
    })();
  }, [load]);

  const decide = async (escalation: SentinelEscalation, verb: "acknowledge" | "resolve") => {
    let note = "";
    if (verb === "resolve") {
      const answer = window.prompt("Resolution note (what did you decide, and why)?");
      // Cancel is not a decision: a null answer must record nothing.
      if (answer === null) return;
      note = answer;
    }
    setPending(`${verb}:${escalation.escalation_id}`);
    setRowError(null);
    try {
      const result =
        verb === "acknowledge"
          ? await acknowledgeSentinelEscalation(escalation.escalation_id)
          : await resolveSentinelEscalation(escalation.escalation_id, note);
      props.onNotice(result.note ?? `Recorded the ${verb} decision.`);
      // Re-read the list rather than painting the click: a refused write leaves
      // the row exactly where it was.
      await load();
    } catch (e) {
      // A refusal is the answer, kept in the server's own words.
      setRowError({ id: escalation.escalation_id, message: failureText(e) });
    } finally {
      setPending(null);
    }
  };

  return (
    <SettingsCard
      title="Human handoffs"
      description="Escalations the engine could not close. Recording a decision is admin-only and changes no engine state."
    >
      <div className="space-y-2 py-3">
        <StateBoundary
          loading={!rows && !error}
          skeleton={<SkeletonList rows={2} />}
          error={!rows && error ? `Sentinel handoffs unavailable: ${error}` : null}
          onRetry={() => void load()}
        >
          {rows ? (
            <div className="space-y-2">
              {rows.truncated && <Badge tone="amber">showing {rows.returned} of {rows.total}</Badge>}
              {error && <ErrorBox message={`The handoff queue could not be refreshed: ${error}`} onRetry={() => void load()} />}

              <DataTablePage
                caption={`Human handoffs (${rows.total} returned by this read, in store order)`}
                rows={rows.escalations}
                rowKey={(row) => row.escalation_id}
                columns={[
                  {
                    id: "opened",
                    header: "Opened",
                    cell: (row) => row.created_at ?? "not reported",
                  },
                  {
                    id: "fault",
                    header: "Fault",
                    cell: (row) => (
                      <div className="space-y-0.5">
                        <div className="font-mono text-xs text-agent-ink-secondary">
                          {row.kind ?? "kind not reported"}
                          {row.subject ? ` · ${row.subject}` : ""}
                        </div>
                        <div>{row.detail ?? "no detail recorded"}</div>
                        <div className="text-agent-ink-secondary">
                          signal: {row.signal_id ?? "not reported"} · raised: {row.raised_at ?? "not reported"}
                        </div>
                      </div>
                    ),
                  },
                  {
                    id: "status",
                    header: "State",
                    cell: (row) => (
                      <Badge tone={handoffStateTone(row.state)}>
                        {row.state ?? "state not reported"}
                      </Badge>
                    ),
                  },
                  {
                    id: "updated",
                    header: "Updated",
                    cell: (row) => row.updated_at ?? "not reported",
                  },
                  {
                    id: "decision",
                    header: "Decision",
                    cell: (row) => (
                      <div>
                        {row.state === "open" ? (
                          <div className="flex flex-wrap gap-1.5">
                            <Btn
                              disabled={pending !== null}
                              onClick={() => void decide(row, "acknowledge")}
                              ariaLabel="Acknowledge: marks this handoff as seen. It resolves nothing and repairs nothing."
                            >
                              Acknowledge
                            </Btn>
                            <Btn
                              variant="ghost"
                              disabled={pending !== null}
                              onClick={() => void decide(row, "resolve")}
                              ariaLabel="Resolve: records the human decision with a note. It changes no engine state."
                            >
                              Resolve
                            </Btn>
                          </div>
                        ) : row.state === "acknowledged" ? (
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-agent-ink-secondary">seen, not resolved</span>
                            <Btn
                              variant="ghost"
                              disabled={pending !== null}
                              onClick={() => void decide(row, "resolve")}
                              ariaLabel="Resolve: records the human decision with a note. It changes no engine state."
                            >
                              Resolve
                            </Btn>
                          </div>
                        ) : (
                          <span className="text-agent-ink-secondary">
                            {row.state === "resolved" ? "resolved" : "no decision offered"}
                          </span>
                        )}
                        {pending === `acknowledge:${row.escalation_id}` && <span className="ml-1 text-agent-ink-secondary">recording…</span>}
                        {pending === `resolve:${row.escalation_id}` && <span className="ml-1 text-agent-ink-secondary">recording…</span>}
                        {rowError?.id === row.escalation_id && (
                          <div className="mt-1 text-agent-status-error">{rowError.message}</div>
                        )}
                      </div>
                    ),
                  },
                ]}
                empty={
                  <EmptyState
                    title="Nothing is waiting on a human"
                    hint="The store was read and held no Sentinel escalation — a measurement, not a success claim."
                  />
                }
              />

              <p className="text-xs text-agent-ink-secondary">
                An escalation is a handoff, not a fault count: one record covers one (fingerprint, reason) while it
                stays open. Recording a decision is admin-only and changes no engine state.
              </p>
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/* ══ Pass controls ═════════════════════════════════════════════════════ */

function PassControls(props: { onNotice: (message: string) => void; onRan: () => void }) {
  const [running, setRunning] = useState(false);
  const [runError, setRunError] = useState<string | null>(null);
  const [report, setReport] = useState<SentinelPassReport | null>(null);

  const runPass = async () => {
    setRunning(true);
    setRunError(null);
    try {
      // auto_heal is ALWAYS sent explicitly, and always false: the server
      // refuses true with 422, so omission would only hide which pass ran.
      const result = await runSentinelPass(false);
      setReport(result);
      props.onNotice(
        `Sentinel pass finished: ${result.signals === null ? "signals not reported" : `${result.signals} signal(s)`}, ${result.escalations === null ? "escalations not reported" : `${result.escalations} escalation(s)`}.`,
      );
      props.onRan();
    } catch (e) {
      setRunError(failureText(e));
    } finally {
      setRunning(false);
    }
  };

  const kindEntries = report ? Object.entries(report.by_kind) : [];
  const checkedEntries = report ? Object.entries(report.checked) : [];

  return (
    <SettingsCard
      title="Run one pass"
      description="Starts one observe-only pass on a worker thread; it is journaled at the same choke point the supervisor loop uses."
    >
      <SettingsRow label="Run Sentinel pass (observe-only)" description="POST /api/autonomy/sentinel/run with auto_heal=false">
        <Btn
          disabled={running}
          onClick={() => void runPass()}
          ariaLabel={`${running ? "Running" : "Run Sentinel pass"}: POST /api/autonomy/sentinel/run with auto_heal=false - runs observe-only on a worker thread and is journaled at the same choke point the supervisor loop uses. The server refuses auto_heal=true with 422; there is no repair mode.`}
        >
          <Activity className="size-3.5" /> {running ? "Running…" : "Run Sentinel pass (observe-only)"}
        </Btn>
      </SettingsRow>
      <div className="space-y-2 py-3">
        <p className="text-xs text-agent-ink-secondary">
          Safety model: this server runs observe-only Sentinel passes. A pass reads the declared
          sources, records what it found and raises a handoff for every high-severity signal.
          It performs no repair, verification or revert: a request with auto_heal=true is refused
          with 422 rather than run as an observe pass.
          An unknown signal kind is escalated, never guessed at.
        </p>
        {runError && <ErrorBox message={`Sentinel pass failed: ${runError}`} onRetry={() => setRunError(null)} />}
        {report && (
          <div className="space-y-1 text-xs">
            <div className="flex flex-wrap items-center gap-2">
              <Badge
                tone={
                  report.escalations !== null && report.escalations > 0
                    ? "amber"
                    : report.signals !== null && report.signals > 0
                      ? "green"
                      : "gray"
                }
              >
                pass {report.state ?? "state not reported"}
              </Badge>
              <span className="text-agent-ink-secondary">
                signals {report.signals ?? "not reported"} · escalations {report.escalations ?? "not reported"}
              </span>
              <span className="text-agent-ink-secondary">
                finished {report.finished_at ?? "not reported"}
              </span>
              {report.id && <span className="font-mono text-agent-ink-secondary">{report.id}</span>}
            </div>
            {kindEntries.length > 0 && (
              <p className="text-agent-ink-secondary">
                by kind: {kindEntries.map(([kind, count]) => `${kind} ${count}`).join(", ")}
              </p>
            )}
            <p className="text-agent-ink-secondary">
              checked:{" "}
              {checkedEntries.length === 0
                ? "the pass reported no checked sources"
                : checkedEntries.map(([name, ok]) => `${name} ${ok ? "yes" : "no"}`).join(" · ")}
            </p>
          </div>
        )}
      </div>
    </SettingsCard>
  );
}

/* ══ Pass history ══════════════════════════════════════════════════════ */

function HistoryPanel(_props: { refreshKey: number }) {
  const [reports, setReports] = useState<SentinelReports | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setReports(await getSentinelReports());
      setError(null);
    } catch (e) {
      setError(failureText(e));
    }
  }, []);

  useEffect(() => {
    void (async () => {
      await load();
    })();
  }, [load]);

  return (
    <SettingsCard
      title="Pass history (durable ledger)"
      description="Every recorded pass, in the order the store returned it (most recently updated first). The ledger is the record; this view is one reading of it."
    >
      <div className="space-y-2 py-3">
        <StateBoundary
          loading={!reports && !error}
          skeleton={<SkeletonList rows={2} />}
          error={!reports && error ? `Sentinel report journal unreadable: ${error}` : null}
          onRetry={() => void load()}
        >
          {reports ? (
            <div className="space-y-2">
              {error && <ErrorBox message={`The journal could not be refreshed: ${error}`} onRetry={() => void load()} />}
              {reports.reports.length === 0 ? (
                <EmptyState
                  title="No passes recorded yet"
                  hint="The ledger is empty. Run a pass above; whatever the engine really records will appear here verbatim."
                />
              ) : (
                <>
                  <p className="text-xs text-agent-ink-secondary">
                    {reports.reports.length} pass(es) returned by this read
                  </p>
                  <div className="overflow-x-auto">
                    <table className="w-full text-left text-xs">
                      <caption className="sr-only">
                        Pass history: one row per recorded pass, in the order the store returned them
                      </caption>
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
                          <tr key={entry.id} className="border-t border-agent-line-subtle align-top">
                            <td className="py-1.5 pr-3">
                              {entry.created_at ?? "not reported"}
                              <div className="font-mono text-agent-ink-tertiary">{entry.id || "id not reported"}</div>
                            </td>
                            <td className="py-1.5 pr-3">
                              <Badge tone={entry.state === "completed" ? "green" : "gray"}>
                                {entry.state ?? "not reported"}
                              </Badge>
                            </td>
                            <td className="py-1.5 pr-3">{entry.finished_at ?? "not reported"}</td>
                            <td className="py-1.5 pr-3 tabular-nums">{entry.signals ?? "not reported"}</td>
                            <td className="py-1.5 pr-3 tabular-nums">{entry.escalations ?? "not reported"}</td>
                            <td className="py-1.5 pr-3">
                              {Object.keys(entry.by_kind).length === 0
                                ? "none recorded"
                                : Object.entries(entry.by_kind)
                                    .map(([kind, count]) => `${kind} ${count}`)
                                    .join(", ")}
                            </td>
                            <td className="py-1.5 pr-3">
                              {Object.keys(entry.checked).length === 0
                                ? "not reported"
                                : Object.entries(entry.checked)
                                    .map(([name, ok]) => `${name} ${ok ? "yes" : "no"}`)
                                    .join(" · ")}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </>
              )}
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/* ══ Signals ══════════════════════════════════════════════════════════ */

function SignalsPanel() {
  const [signals, setSignals] = useState<SentinelSignals | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const observe = async () => {
    setLoading(true);
    try {
      setSignals(await getSentinelSignals());
      setError(null);
    } catch (e) {
      setError(failureText(e));
    } finally {
      setLoading(false);
    }
  };

  return (
    <SettingsCard
      title="Signal ledger"
      description="What the Sentinel recorded. This read collects nothing new; a pass is the only route that acts."
    >
      <div className="space-y-2 py-3">
        <Btn variant="ghost" disabled={loading} onClick={() => void observe()}>
          <Radar className="size-3.5" /> {loading ? "Reading…" : "Read signals"}
        </Btn>
        <StateBoundary
          loading={loading}
          skeleton={<SkeletonList rows={2} />}
          error={!signals && error ? `Signal collection failed: ${error}` : null}
          onRetry={() => void observe()}
        >
          {signals ? (
            <div className="space-y-1.5">
              {error && <ErrorBox message={`Signal collection failed: ${error}`} onRetry={() => void observe()} />}
              <div className="flex flex-wrap items-center gap-2 text-xs font-semibold text-agent-ink-secondary">
                <span>Observed signals ({signals.count})</span>
              </div>
              {signals.signals.length === 0 ? (
                <EmptyState
                  title="No signals observed"
                  hint="The ledger held no signal record on this read — that is a measurement, not a success claim."
                />
              ) : (
                <ul className="space-y-1 text-xs">
                  {signals.signals.map((s, index) => (
                    <li
                      key={s.id || `signal-${index}`}
                      className="rounded-lg border border-agent-line-subtle px-2 py-1.5"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge tone={severityTone(s.severity)}>{s.severity ?? "not reported"}</Badge>
                        <span className="font-semibold">{s.kind ?? "kind not reported"}</span>
                        <span className="text-agent-ink-secondary">{s.subject ?? "subject not reported"}</span>
                        <span className="text-agent-ink-secondary">{s.at ?? "time not reported"}</span>
                        <Badge tone={s.state === "open" ? "amber" : "gray"}>{s.state ?? "state not reported"}</Badge>
                      </div>
                      <div>{s.detail ?? "no detail recorded"}</div>
                      <div className="font-mono text-agent-ink-secondary">id {s.id || "not reported"}</div>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}
