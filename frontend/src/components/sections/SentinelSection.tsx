"use client";
import { useNoticeTimer } from "@/lib/use-notice";

// SentinelSection — the autonomous repair loop, finally readable.
//
// Every number on this page comes from the real gateway endpoints in
// backend/app/gateway/routers/autonomy.py (prefix /api/autonomy):
//
//   GET  /sentinel/analytics?limit=N   — the journal folded into one reading
//   GET  /sentinel/kinds               — the declared fault kinds + repair posture
//   GET  /sentinel/escalations?limit=N — human handoffs, oldest first
//   GET  /sentinel/reports?limit=N     — the raw pass journal
//   GET  /sentinel/signals              — observe-only collection
//   POST /sentinel/run                  — one real pass (auto_heal always sent)
//   POST /sentinel/escalations/{id}/acknowledge | /resolve  — admin decisions
//
// The three ground rules this page is built on:
//
//  1. **Six independent reads, six independent failures.** Each panel owns its
//     read, so a corrupt journal or an unreadable escalation store blanks
//     exactly one panel and names which read it was. A single shared read
//     would let one 500 present itself as a whole empty plane.
//  2. **A word is only attached to the counters that earned it.** The health
//     badge renders `analyticsHealthView`, which returns its reason beside its
//     label; the per-kind verdict renders `verdictWords`, and the evidence line
//     under it lists the counts separately. Neither can carry the other's
//     claim, and an unrecognised verdict renders neutral gray, never green.
//  3. **Nothing is painted from a click.** A decision posts, then the list and
//     the escalation itself are re-read; a refused action leaves the row
//     exactly where it was with the server's own sentence under it.
import React, { useCallback, useEffect, useState } from "react";
import {
  acknowledgeSentinelEscalation,
  analyticsHealthView,
  durationText,
  failureText,
  getSentinelAnalytics,
  getSentinelEscalations,
  getSentinelKinds,
  getSentinelReports,
  getSentinelSignals,
  kindEvidenceLine,
  resolveSentinelEscalation,
  runSentinelPass,
  scannedText,
  verdictTone,
  verdictWords,
} from "@/lib/sentinel";
import type {
  SentinelAnalytics,
  SentinelEscalation,
  SentinelEscalations,
  SentinelKinds,
  SentinelKindReading,
  SentinelReports,
  SentinelSignals,
} from "@/lib/sentinel";
import type { SentinelRunReport } from "@/lib/sentinel";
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
 * and in-progress state (a repair-mode toggle, a pending handoff decision, an
 * observed signal list) must survive a tab switch.
 */
function SentinelTabPanel({
  id,
  active,
  children,
}: {
  id: SentinelTab;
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

export function SentinelSection() {
  const [tab, setTab] = useState<SentinelTab>("overview");
  const [refreshKey, setRefreshKey] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);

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
          description="The autonomous repair loop: what it observed, what it repaired, what it reverted, and what a human still has to decide. Every value below is measured by the gateway, never simulated."
          actions={
            <Btn variant="ghost" onClick={() => setRefreshKey((key) => key + 1)}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Sentinel domains"
              items={TAB_IDS.map((id) => ({ id, label: TAB_LABELS[id] }))}
              value={tab}
              onChange={selectTab}
            />
          }
        />

        {notice && <Notice message={notice} />}

        <SentinelTabPanel id="overview" active={tab === "overview"}>
          <AnalyticsPanel refreshKey={refreshKey} />
        </SentinelTabPanel>
        <SentinelTabPanel id="kinds" active={tab === "kinds"}>
          <KindRegistryPanel refreshKey={refreshKey} />
        </SentinelTabPanel>
        <SentinelTabPanel id="handoffs" active={tab === "handoffs"}>
          <HandoffPanel refreshKey={refreshKey} onNotice={flash} />
        </SentinelTabPanel>
        <SentinelTabPanel id="passes" active={tab === "passes"}>
          <PassControls onNotice={flash} onRan={() => setRefreshKey((key) => key + 1)} />
          <HistoryPanel refreshKey={refreshKey} />
        </SentinelTabPanel>
        <SentinelTabPanel id="signals" active={tab === "signals"}>
          <SignalsPanel />
        </SentinelTabPanel>
      </div>
    </div>
  );
}

/* ══ Aggregate readings ═════════════════════════════════════════════════ */

function AnalyticsPanel(props: { refreshKey: number }) {
  const [analytics, setAnalytics] = useState<SentinelAnalytics | null>(null);
  const [window, setWindow] = useState<{ limit: number; total_on_disk: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const envelope = await getSentinelAnalytics();
      setAnalytics(envelope.analytics);
      setWindow({ limit: envelope.limit, total_on_disk: envelope.total_on_disk });
      setError(null);
    } catch (e) {
      // A corrupt journal answers 500 with the file and line. That is a real
      // finding, not an empty plane.
      setError(failureText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, props.refreshKey]);

  return (
    <SettingsCard
      title="Folded analytics"
      description="The durable pass journal folded into one reading; every total names the window it was measured over."
    >
      <div className="space-y-3 py-3">
        <StateBoundary
          loading={loading && !analytics}
          skeleton={<SkeletonList rows={5} />}
          error={!analytics && error ? `Sentinel analytics unavailable: ${error}` : null}
          onRetry={load}
        >
          {analytics ? (
            <div className="space-y-3">
              <HealthBadge analytics={analytics} />

              {error && <ErrorBox message={`The folded reading could not be refreshed: ${error}`} onRetry={load} />}

              <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                <StatCard label="Passes folded" value={String(analytics.passes)} sub={window ? `of ${window.total_on_disk} on disk` : undefined} />
                <StatCard
                  label="Signals scanned"
                  value={scannedText(analytics)}
                  sub={
                    analytics.scanned_total === null && analytics.scanned_reporting_passes > 0
                      ? `${analytics.scanned_reporting_passes} of ${analytics.passes} pass(es) reported a count`
                      : "0 is a measurement; not reported means nobody measured"
                  }
                />
                <StatCard label="Verified repairs" value={String(analytics.fixed_total)} sub="committed after passing the repair gate" />
                <StatCard label="Repairs reverted" value={String(analytics.reverted_total)} sub="failed verification and were rolled back" />
                <StatCard label="Escalations" value={String(analytics.escalated_total)} sub="handed to a strategy or a human" />
                <StatCard label="Fault kinds seen" value={String(analytics.kinds.length)} sub={`${analytics.outcome_count} outcome row(s)`} />
                <StatCard
                  label="Mean pass duration"
                  value={durationText(analytics.duration_mean_s)}
                  sub={`measured on ${analytics.duration_measured_passes} of ${analytics.passes} pass(es)`}
                />
                <StatCard
                  label="Repair vs observe passes"
                  value={
                    analytics.auto_heal_passes === null
                      ? "not reported"
                      : `${analytics.auto_heal_passes} / ${analytics.observe_passes}`
                  }
                  sub={analytics.auto_heal_passes === null ? "no pass reported its auto_heal flag" : "repair / observe"}
                />
              </div>

              {/* The window these totals were measured over. Without it a capped total
                  reads as the whole journal. */}
              {window && window.total_on_disk > analytics.passes && (
                <p className="text-xs text-agent-ink-secondary">
                  {analytics.dropped_by_cap} older pass(es) are outside this window of {window.limit}; these totals
                  describe the window, not the whole journal.
                </p>
              )}
              {analytics.first_recorded_at && (
                <p className="text-xs text-agent-ink-secondary">
                  folded window: {analytics.first_recorded_at} to {analytics.last_recorded_at ?? "unknown"}
                </p>
              )}

              <KindTable kinds={analytics.kinds} />
              <RepeatTable repeats={analytics.repeats} />

              {analytics.errors.length > 0 && (
                <div className="space-y-1">
                  <div className="text-xs font-semibold text-agent-ink-secondary">Errors recorded in the folded window</div>
                  <ul className="list-disc pl-4 text-xs text-agent-status-error">
                    {analytics.errors.map((e, i) => (
                      <li key={i}>{e}</li>
                    ))}
                  </ul>
                </div>
              )}

              <ul className="space-y-0.5 text-xs text-agent-ink-secondary">
                {analytics.disclosures.map((d) => (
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

/* ══ Fault intelligence ═════════════════════════════════════════════════ */

function KindTable(props: { kinds: SentinelKindReading[] }) {
  return (
    <DataTablePage
      caption={`Fault intelligence (${props.kinds.length} kind(s), worst first)`}
      rows={props.kinds}
      rowKey={(kind) => kind.kind}
      columns={[
        {
          id: "kind",
          header: "Kind",
          cell: (kind) => <span className="font-semibold">{kind.kind}</span>,
        },
        {
          id: "verdict",
          header: "Verdict",
          cell: (kind) => <Badge tone={verdictTone(kind.verdict)}>{verdictWords(kind.verdict)}</Badge>,
        },
        {
          id: "recorded",
          header: "What the engine recorded",
          cell: (kind) => (
            <div className="space-y-0.5">
              <div>{kindEvidenceLine(kind)}</div>
              <OutcomeBar kind={kind} />
              {kind.unknown_statuses.length > 0 && (
                <div className="text-agent-ink-secondary">
                  status words this build does not name: {kind.unknown_statuses.join(", ")}
                </div>
              )}
            </div>
          ),
        },
        {
          id: "passes",
          header: "Passes",
          cell: (kind) => <span className="tabular-nums">{kind.passes}</span>,
        },
        {
          id: "distinct",
          header: "Distinct faults",
          cell: (kind) => <span className="tabular-nums">{kind.distinct_fingerprints}</span>,
        },
        { id: "first", header: "First seen", cell: (kind) => kind.first_seen ?? "not reported" },
        { id: "last", header: "Last seen", cell: (kind) => kind.last_seen ?? "not reported" },
      ]}
      empty={
        <EmptyState
          title="No fault kinds in this window"
          hint="The folded passes recorded no per-signal outcomes. That is a measurement of what the engine wrote, not a claim that nothing failed."
        />
      }
    />
  );
}

/**
 * The fixed/reverted/escalated split for one kind, as a three-segment bar.
 *
 * The width of each segment is its share of the kind's own occurrences, so a
 * kind with one repair and nine escalations visibly carries the nine — the
 * verdict word alone cannot say that, and the numbers alone are slow to read.
 * A kind with no named status renders no bar rather than an empty one.
 */
function OutcomeBar(props: { kind: SentinelKindReading }) {
  const { kind } = props;
  const named = kind.fixed + kind.reverted + kind.escalated + kind.skipped;
  if (named <= 0) return null;
  const share = (value: number) => `${Math.round((value / named) * 100)}%`;
  return (
    <div className="mt-1 flex h-1.5 w-full max-w-40 overflow-hidden rounded-full bg-agent-surface-raised" aria-hidden="true">
      {kind.fixed > 0 && <div className="bg-agent-status-online" style={{ width: share(kind.fixed) }} />}
      {kind.reverted > 0 && <div className="bg-agent-status-attention" style={{ width: share(kind.reverted) }} />}
      {kind.escalated > 0 && <div className="bg-agent-status-error" style={{ width: share(kind.escalated) }} />}
      {kind.skipped > 0 && <div className="bg-agent-ink-tertiary" style={{ width: share(kind.skipped) }} />}
    </div>
  );
}

function RepeatTable(props: { repeats: SentinelAnalytics["repeats"] }) {
  if (props.repeats.length === 0) return null;
  return (
    <div className="space-y-1.5">
      <p className="text-xs text-agent-ink-secondary">
        A fingerprint recurring is not automatically a failure — a flapping tool spans two passes. It is
        the row that says whether a repair held, so it carries its kind&apos;s verdict beside the count.
      </p>
      <DataTablePage
        caption={`Faults that came back (${props.repeats.length} fingerprint(s))`}
        rows={props.repeats}
        rowKey={(repeat) => repeat.fingerprint}
        columns={[
          {
            id: "fingerprint",
            header: "Fingerprint",
            cell: (repeat) => <span className="font-mono">{repeat.fingerprint}</span>,
          },
          { id: "kind", header: "Kind", cell: (repeat) => repeat.kind },
          {
            id: "passes",
            header: "Passes",
            cell: (repeat) => <span className="tabular-nums">{repeat.passes}</span>,
          },
          {
            id: "occurrences",
            header: "Occurrences",
            cell: (repeat) => <span className="tabular-nums">{repeat.occurrences}</span>,
          },
          { id: "last", header: "Last seen", cell: (repeat) => repeat.last_seen ?? "not reported" },
          {
            id: "verdict",
            header: "Kind verdict",
            cell: (repeat) => <Badge tone={verdictTone(repeat.verdict)}>{verdictWords(repeat.verdict)}</Badge>,
          },
        ]}
        empty={<span className="text-agent-ink-secondary">No recurring fingerprint in this window.</span>}
      />
    </div>
  );
}

/* ══ The declared repair posture ════════════════════════════════════════ */

function KindRegistryPanel(props: { refreshKey: number }) {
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
    void load();
  }, [load, props.refreshKey]);

  return (
    <SettingsCard
      title="Declared repair posture"
      description="What the loop knows how to repair, read from the declared registry rather than inferred from a pass."
    >
      <div className="space-y-2 py-3">
        <StateBoundary
          loading={!kinds && !error}
          skeleton={<SkeletonList rows={2} />}
          error={!kinds && error ? `Fault-kind registry unavailable: ${error}` : null}
          onRetry={load}
        >
          {kinds ? (
            <div className="space-y-2">
              {error && <ErrorBox message={`The registry could not be refreshed: ${error}`} onRetry={load} />}
              <DataTablePage
                caption={`Fault-kind registry (${kinds.kinds.length} declared)`}
                rows={kinds.kinds}
                rowKey={(entry) => entry.kind}
                columns={[
                  {
                    id: "kind",
                    header: "Kind",
                    cell: (entry) => <span className="font-semibold">{entry.kind}</span>,
                  },
                  {
                    id: "strategy",
                    header: "Repair strategy",
                    cell: (entry) => (
                      <span className="flex flex-wrap items-center gap-1">
                        <Badge tone={entry.repair_registered ? "green" : "gray"}>
                          {entry.repair_registered ? "registered" : "none"}
                        </Badge>
                        {!entry.recognised && (
                          <Badge tone="amber" title="This repair target is not in the loop's recognised kinds">
                            unrecognised
                          </Badge>
                        )}
                      </span>
                    ),
                  },
                  {
                    id: "meaning",
                    header: "What that means",
                    cell: (entry) => (
                      <span className="text-agent-ink-secondary">{entry.repair_note ?? "not reported"}</span>
                    ),
                  },
                ]}
                empty={<span className="text-agent-ink-secondary">The registry declared no fault kinds.</span>}
              />
              {Object.keys(kinds.verification_commands).length > 0 && (
                <p className="text-xs text-agent-ink-secondary">
                  A repair may only commit after these checks pass:{" "}
                  {Object.entries(kinds.verification_commands)
                    .map(([name, command]) => `${name} (${command.join(" ")})`)
                    .join("; ")}
                </p>
              )}
              <ul className="space-y-0.5 text-xs text-agent-ink-secondary">
                {kinds.disclosures.map((d) => (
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
      // 503 naming the file: "could not look" must never render as "nothing is
      // waiting on a human".
      setError(failureText(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, props.refreshKey]);

  const decide = async (escalation: SentinelEscalation, verb: "acknowledge" | "resolve") => {
    const note = verb === "resolve" ? window.prompt("Resolution note (what did you decide, and why)?") ?? "" : "";
    setPending(`${verb}:${escalation.escalation_id}`);
    setRowError(null);
    try {
      const result =
        verb === "acknowledge"
          ? await acknowledgeSentinelEscalation(escalation.escalation_id, "operator")
          : await resolveSentinelEscalation(escalation.escalation_id, "operator", note);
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
          onRetry={load}
        >
          {rows ? (
            <div className="space-y-2">
              {rows.truncated && <Badge tone="amber">showing newest {rows.returned}</Badge>}
              {error && <ErrorBox message={`The handoff queue could not be refreshed: ${error}`} onRetry={load} />}

              <DataTablePage
                caption={`Human handoffs (${rows.total} on record)`}
                rows={rows.escalations}
                rowKey={(row) => row.escalation_id}
                columns={[
                  {
                    id: "opened",
                    header: "Opened",
                    cell: (row) => row.created_at_iso ?? "not reported",
                  },
                  {
                    id: "fault",
                    header: "Fault",
                    cell: (row) => (
                      <div className="space-y-0.5">
                        <div className="font-mono text-xs text-agent-ink-secondary">{row.task_id ?? "no fingerprint"}</div>
                        <div>{row.detail ?? "no detail recorded"}</div>
                        <div className="text-agent-ink-secondary">
                          reason: {row.reason ?? "not reported"}
                          {row.reason_class ? ` (${row.reason_class})` : ""}
                        </div>
                      </div>
                    ),
                  },
                  {
                    id: "attempts",
                    header: "Attempts",
                    cell: (row) => (
                      <span className="tabular-nums">
                        {row.attempt ?? "not reported"}
                        {row.max_attempts !== null ? ` / ${row.max_attempts}` : ""}
                      </span>
                    ),
                  },
                  {
                    id: "status",
                    header: "Status",
                    cell: (row) => (
                      <Badge tone={row.status === "open" ? "amber" : row.status === "resolved" ? "green" : "gray"}>
                        {row.status ?? "status not reported"}
                      </Badge>
                    ),
                  },
                  {
                    id: "decided-by",
                    header: "Decided by",
                    cell: (row) => row.resolved_by ?? row.acknowledged_by ?? "nobody yet",
                  },
                  {
                    id: "decision",
                    header: "Decision",
                    cell: (row) => (
                      <div>
                        {row.status === "open" ? (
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
                        ) : (
                          <span className="text-agent-ink-secondary">
                            {row.resolution ? row.resolution : "no note recorded"}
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
              <ul className="space-y-0.5 text-xs text-agent-ink-secondary">
                {rows.disclosures.map((d) => (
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

/* ══ Pass controls ═════════════════════════════════════════════════════ */

function PassControls(props: { onNotice: (message: string) => void; onRan: () => void }) {
  const [autoHeal, setAutoHeal] = useState(false);
  const [running, setRunning] = useState(false);
  const [runError, setRunError] = useState<string | null>(null);
  const [report, setReport] = useState<SentinelRunReport | null>(null);

  const runPass = async () => {
    setRunning(true);
    setRunError(null);
    try {
      // auto_heal is ALWAYS sent explicitly; omission is never a way to
      // request a repair pass.
      const result = await runSentinelPass(autoHeal);
      setReport(result);
      props.onNotice(`Sentinel pass finished: ${result.summary || "no summary returned"}`);
      props.onRan();
    } catch (e) {
      setRunError(failureText(e));
    } finally {
      setRunning(false);
    }
  };

  return (
    <SettingsCard
      title="Run one pass"
      description="Starts one real pass on a worker thread; it is journaled at the same choke point the supervisor loop uses."
    >
      <SettingsRow label="Repair mode" description="off by default — observe-only">
        <label className="flex items-center gap-1.5 text-xs">
          <input
            type="checkbox"
            checked={autoHeal}
            onChange={(e) => setAutoHeal(e.target.checked)}
            className="size-3.5"
          />
          <span>repair</span>
        </label>
      </SettingsRow>
      <SettingsRow label={autoHeal ? "Run repair pass" : "Run observe pass"} description="POST /api/autonomy/sentinel/run">
        <Btn
          disabled={running}
          onClick={runPass}
          ariaLabel={`${running ? "Running" : autoHeal ? "Run repair pass" : "Run observe pass"}: POST /api/autonomy/sentinel/run - runs on a worker thread and is journaled at the same choke point the supervisor loop uses`}
        >
          <Activity className="size-3.5" /> {running ? "Running…" : autoHeal ? "Run repair pass" : "Run observe pass"}
        </Btn>
      </SettingsRow>
      <div className="space-y-2 py-3">
        <p className="text-xs text-agent-ink-secondary">
          Safety model: a repair pass checkpoints the files it is about to touch, applies a bounded set of
          verified fixes, re-runs the checks and reverts anything that comes back red before it may commit.
          An unknown signal kind is escalated, never guessed at. An observe pass registers no repair
          strategy at all, so every signal it meets is escalated.
        </p>
        {runError && <ErrorBox message={`Sentinel pass failed: ${runError}`} onRetry={() => setRunError(null)} />}
        {report && (
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <Badge tone={report.fixed > 0 ? "green" : report.escalated > 0 ? "amber" : "gray"}>
              {report.summary || "no summary returned"}
            </Badge>
            <span className="text-agent-ink-secondary">
              scanned {report.scanned} · fixed {report.fixed} · reverted {report.reverted} · escalated{" "}
              {report.escalated}
              {report.errors.length ? ` · ${report.errors.length} error(s)` : ""}
            </span>
            <span className="text-agent-ink-secondary">{durationText(report.duration_s)}</span>
          </div>
        )}
      </div>
    </SettingsCard>
  );
}

/* ══ Pass history ══════════════════════════════════════════════════════ */

function HistoryPanel(props: { refreshKey: number }) {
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
    void load();
  }, [load, props.refreshKey]);

  return (
    <SettingsCard
      title="Pass history (durable journal)"
      description="Every recorded pass, newest first. The journal on disk is the record; this view is one reading of it."
    >
      <div className="space-y-2 py-3">
        <StateBoundary
          loading={!reports && !error}
          skeleton={<SkeletonList rows={2} />}
          error={!reports && error ? `Sentinel report journal unreadable: ${error}` : null}
          onRetry={load}
        >
          {reports ? (
            <div className="space-y-2">
              {error && <ErrorBox message={`The journal could not be refreshed: ${error}`} onRetry={load} />}
              {reports.reports.length === 0 ? (
                <EmptyState
                  title="No passes recorded yet"
                  hint="The journal is empty. Run a pass above, or enable the sentinel loop in autonomy config — whatever the engine really records will appear here verbatim."
                />
              ) : (
                <>
                  <p className="text-xs text-agent-ink-secondary">
                    {reports.total} pass(es) on disk
                    {reports.cap !== null ? ` · showing newest ${reports.reports.length}` : ""} · {reports.source}
                  </p>
                  <div className="overflow-x-auto">
                    <table className="w-full text-left text-xs">
                      <caption className="sr-only">Pass history: one row per recorded pass, newest first</caption>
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
                                {entry.trigger ?? "not reported"}
                                {entry.auto_heal !== null && (
                                  <Badge tone={entry.auto_heal ? "amber" : "gray"}>{entry.auto_heal ? "repair" : "observe"}</Badge>
                                )}
                              </td>
                              <td className="py-1.5 pr-3 tabular-nums">{entry.report.scanned}</td>
                              <td className="py-1.5 pr-3 tabular-nums">{entry.report.fixed}</td>
                              <td className="py-1.5 pr-3 tabular-nums">{entry.report.reverted}</td>
                              <td className="py-1.5 pr-3 tabular-nums">{entry.report.escalated}</td>
                              <td className="py-1.5 pr-3">{durationText(entry.report.duration_s)}</td>
                              <td className="py-1.5 pr-3">
                                {entry.report.errors.length === 0 ? (
                                  <span className="text-agent-ink-secondary">none</span>
                                ) : (
                                  <ul className="list-disc pl-4 text-agent-status-error">
                                    {entry.report.errors.map((e, i) => (
                                      <li key={i}>{e}</li>
                                    ))}
                                  </ul>
                                )}
                              </td>
                            </tr>
                            <tr className="border-t border-agent-line-subtle">
                              <td colSpan={8} className="py-1.5 pr-3">
                                <p className="text-xs">
                                  {entry.report.summary || "The pass recorded no summary."}
                                </p>
                                {entry.report.outcomes.length === 0 && (
                                  <p className="text-xs text-agent-ink-secondary">
                                    No per-outcome detail recorded — the counts above are the whole record.
                                  </p>
                                )}
                              </td>
                            </tr>
                          </React.Fragment>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  <ul className="space-y-0.5 text-xs text-agent-ink-secondary">
                    {reports.disclosures.map((d) => (
                      <li key={d}>{d}</li>
                    ))}
                  </ul>
                </>
              )}
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/* ══ Observe-only signals ══════════════════════════════════════════════ */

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

  const severityTone = (severity: string) => (severity === "critical" ? "red" : severity === "high" ? "amber" : "gray");

  return (
    <SettingsCard
      title="Live signals"
      description="Collects what the configured sources can see right now. Nothing is diagnosed, fixed or committed."
    >
      <div className="space-y-2 py-3">
        <Btn variant="ghost" disabled={loading} onClick={observe}>
          <Radar className="size-3.5" /> {loading ? "Observing…" : "Observe now"}
        </Btn>
        <StateBoundary
          loading={loading}
          skeleton={<SkeletonList rows={2} />}
          error={!signals && error ? `Signal collection failed: ${error}` : null}
          onRetry={observe}
        >
          {signals ? (
            <div className="space-y-1.5">
              {error && <ErrorBox message={`Signal collection failed: ${error}`} onRetry={observe} />}
              <div className="flex flex-wrap items-center gap-2 text-xs font-semibold text-agent-ink-secondary">
                <span>Observed signals ({signals.count})</span>
                <Badge tone={signals.observe_only && !signals.fixes_applied ? "blue" : "amber"}>
                  {signals.observe_only && !signals.fixes_applied ? "observe-only" : "check the report"}
                </Badge>
              </div>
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
                        <Badge tone={severityTone(s.severity)}>{s.severity}</Badge>
                        <span className="font-semibold">{s.kind}</span>
                        <span className="text-agent-ink-secondary">{s.source}</span>
                        <span className="text-agent-ink-secondary">{s.detected_at}</span>
                      </div>
                      <div>{s.message}</div>
                      <div className="text-agent-ink-secondary">fingerprint {s.fingerprint}</div>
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
