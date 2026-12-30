"use client";

import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  FileCode,
  Flame,
  Layers,
  Play,
  RefreshCw,
  Sparkles,
} from "lucide-react";
import React, { useCallback, useEffect, useState } from "react";
import { PageHeader, PageTabs, StateBoundary } from "@/components/patterns";
import { GroupCoordinationPanel } from "@/components/sections/GroupCoordinationPanel";
import { Badge, Btn, EmptyState, ErrorBox, Notice, SkeletonList, StatCard } from "@/components/ui";
import {
  createEnterpriseRFC,
  type DAGSprint,
  type EnterpriseHierarchyChart,
  type EnterpriseRFC,
  type EnterpriseTelemetry,
  fetchCouncilReleases,
  fetchEnterpriseHierarchy,
  fetchEnterpriseRFCs,
  fetchEnterpriseTelemetry,
  fetchEnterpriseTreasury,
  fetchMissionPipeline,
  type ReleaseCandidate,
  resetTreasuryCircuitBreaker,
  runHoldoutBenchmark,
  signCouncilRelease,
  stepSprintDAG,
  type TreasuryTelemetry,
  triggerEnterpriseHeartbeat,
} from "@/lib/enterprise";
import { errMsg } from "@/lib/http";
import {
  provenanceTone,
  sectionEmptyTitle,
  sectionErrorTitle,
  sectionHasData,
  TAB_SECTION,
  tabBadge,
  telemetryStripProvenance,
  WAR_ROOM_TABS,
  type WarRoomSectionKey,
  type WarRoomTabId,
} from "@/lib/war-room-view";

/**
 * A titled block inside a tab panel.
 *
 * The tab bar names the domain; this names one independent read inside it, so a
 * long panel reads as a stack of labelled sections instead of a row wall. The
 * heading id is generated because the same title text can appear in more than
 * one panel.
 */
function PanelSection({
  title,
  icon,
  className,
  children,
}: {
  title: React.ReactNode;
  icon?: React.ReactNode;
  className?: string;
  children: React.ReactNode;
}) {
  const titleId = React.useId();
  return (
    <section aria-labelledby={titleId} className={`space-y-3 ${className ?? ""}`}>
      <h2
        id={titleId}
        className="text-xs font-bold uppercase tracking-wider text-muted-foreground flex items-center gap-2"
      >
        {icon}
        {title}
      </h2>
      {children}
    </section>
  );
}

export function WarRoomSection() {
  // `coordination` is the default because it is the only tab that reports
  // measured execution. Everything below it is synthetic preview telemetry, so
  // landing on it first would put the least honest number in the header slot.
  const [subTab, setSubTab] = useState<WarRoomTabId>("coordination");
  // The live room the coordination panel watches. Separate from the synthetic
  // enterprise views above, which have no room of their own.
  const [liveRoom, setLiveRoom] = useState("");
  /**
   * Whether the synthetic preview telemetry is expanded.
   *
   * Starts closed: the six preview cards used to render before the tab bar, so
   * a surface whose one measured tab is `coordination` opened on synthetic
   * numbers — the exact inversion the default-tab comment below describes.
   * Closing it puts navigation first and leaves every card one click away.
   */
  const [previewOpen, setPreviewOpen] = useState(false);
  const [loading, setLoading] = useState(true);
  const [actionLoading, setActionLoading] = useState(false);
  /** A failed action and its own retry, so Try again repeats the action, not a re-read. */
  const [actionError, setActionError] = useState<{ message: string; retry: () => void } | null>(
    null,
  );
  // One entry per section whose read failed, keyed by section. This is the
  // shape that replaces a single `setError`: six routes, six independent
  // outcomes, so one 404 cannot blank a tab that answered perfectly well.
  const [sectionErrors, setSectionErrors] = useState<Partial<Record<WarRoomSectionKey, string>>>(
    {},
  );

  // Core Data States
  const [telemetry, setTelemetry] = useState<EnterpriseTelemetry | null>(null);
  const [hierarchy, setHierarchy] = useState<EnterpriseHierarchyChart | null>(null);
  const [rfcs, setRfcs] = useState<EnterpriseRFC[]>([]);
  const [treasury, setTreasury] = useState<TreasuryTelemetry | null>(null);
  const [sprints, setSprints] = useState<DAGSprint[]>([]);
  const [releases, setReleases] = useState<ReleaseCandidate[]>([]);

  // Selection states
  const [selectedRfcId, setSelectedRfcId] = useState<string | null>(null);
  const [newRfcTitle, setNewRfcTitle] = useState("");
  const [newRfcProposal, setNewRfcProposal] = useState("");
  const [showRfcModal, setShowRfcModal] = useState(false);

  /**
   * Read every enterprise surface, each free to fail alone.
   *
   * The single `Promise.all` this replaced had two failure modes: one rejected
   * route blanked all six, and because the treasury tab's body was gated on
   * `treasury &&`, a null treasury rendered *nothing* — no error, no empty
   * state, no skeleton. A blank panel is the worst possible answer to "what is
   * the treasury?", because it is indistinguishable from a UI that never
   * loaded. Each section now carries its own reason, and its own wording for
   * "the server said there is nothing here".
   */
  const loadAll = useCallback(async () => {
    setLoading(true);
    setActionError(null);
    setSectionErrors({});

    const [tel, hier, rfcList, treas, pipeline, rels] = await Promise.allSettled([
      fetchEnterpriseTelemetry(),
      fetchEnterpriseHierarchy(),
      fetchEnterpriseRFCs(),
      fetchEnterpriseTreasury(),
      fetchMissionPipeline(),
      fetchCouncilReleases(),
    ]);

    const failed: Partial<Record<WarRoomSectionKey, string>> = {};
    const settle = <T,>(key: WarRoomSectionKey, result: PromiseSettledResult<T>) => {
      if (result.status === "rejected") failed[key] = errMsg(result.reason);
    };
    settle("telemetry", tel);
    settle("hierarchy", hier);
    settle("rfcs", rfcList);
    settle("treasury", treas);
    settle("missions", pipeline);
    settle("council", rels);
    setSectionErrors(failed);

    // A rejected read leaves the previous value in place rather than clearing
    // it: this tab worked a moment ago, and "the newest attempt failed" is a
    // different fact from "there is nothing here". The error beside it says
    // which one the operator is looking at.
    if (tel.status === "fulfilled") setTelemetry(tel.value);
    if (hier.status === "fulfilled") setHierarchy(hier.value);
    if (rfcList.status === "fulfilled") {
      setRfcs(rfcList.value);
      const firstRfc = rfcList.value[0];
      if (firstRfc) setSelectedRfcId((current) => current ?? firstRfc.rfc_id);
    }
    if (treas.status === "fulfilled") setTreasury(treas.value);
    if (pipeline.status === "fulfilled") setSprints(pipeline.value?.sprints || []);
    if (rels.status === "fulfilled") setReleases(rels.value);

    setLoading(false);
  }, []);

  const runAction = async (action: () => Promise<void>, retry: () => void) => {
    setActionLoading(true);
    setActionError(null);
    try {
      await action();
    } catch (error) {
      setActionError({ message: errMsg(error), retry });
    } finally {
      setActionLoading(false);
    }
  };

  useEffect(() => {
    // External reads: the loader updates state only after the API answers.
    void (async () => {
      await loadAll();
    })();
  }, [loadAll]);

  const handleHeartbeat = () =>
    runAction(
      async () => {
        const res = await triggerEnterpriseHeartbeat();
        if (res.telemetry) setTelemetry(res.telemetry);
        await loadAll();
      },
      () => void handleHeartbeat(),
    );

  const handleStepDAG = (sprintId: string) =>
    runAction(
      async () => {
        await stepSprintDAG(sprintId);
        const pipe = await fetchMissionPipeline();
        setSprints(pipe?.sprints || []);
      },
      () => void handleStepDAG(sprintId),
    );

  const handleRunBenchmark = (releaseId: string) =>
    runAction(
      async () => {
        await runHoldoutBenchmark(releaseId);
        const rels = await fetchCouncilReleases();
        setReleases(rels);
      },
      () => void handleRunBenchmark(releaseId),
    );

  const handleSign = (releaseId: string, role: string, bot: string) =>
    runAction(
      async () => {
        await signCouncilRelease(releaseId, role, bot);
        const rels = await fetchCouncilReleases();
        setReleases(rels);
      },
      () => void handleSign(releaseId, role, bot),
    );

  const handleResetCircuitBreaker = (deptId: string) =>
    runAction(
      async () => {
        await resetTreasuryCircuitBreaker(deptId);
        const treas = await fetchEnterpriseTreasury();
        setTreasury(treas);
      },
      () => void handleResetCircuitBreaker(deptId),
    );

  /** Submit one RFC draft; a retry repeats this exact write, not a page read. */
  const submitRfc = (title: string, proposal: string) =>
    runAction(
      async () => {
        const created = await createEnterpriseRFC({
          title,
          author_bot: "bot-cto",
          department: "architecture",
          summary: `${proposal.slice(0, 100)}...`,
          proposal_content: proposal,
          affected_departments: ["engineering", "architecture", "security"],
        });
        setRfcs((current) => [created, ...current]);
        setSelectedRfcId(created.rfc_id);
        setNewRfcTitle("");
        setNewRfcProposal("");
        setShowRfcModal(false);
      },
      () => void submitRfc(title, proposal),
    );

  const handleCreateRfc = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newRfcTitle.trim() || !newRfcProposal.trim()) return;
    await submitRfc(newRfcTitle, newRfcProposal);
  };

  const selectedRfc = rfcs.find((r) => r.rfc_id === selectedRfcId);

  // The hierarchy read is a flat chief roster; the richer org tree is
  // optional. Normalised once so the body renders what arrived instead of
  // crashing on a field this Gateway version never sends.
  const chiefs = hierarchy?.chiefs ?? [];
  const csuite = hierarchy?.csuite ?? [];
  const departments = hierarchy?.departments ?? [];

  // Which independent read the open tab draws from, and whether that read has
  // produced anything. Computed once so the tab bar, the status block and the
  // body can never disagree about which of the three states applies.
  const activeSection = TAB_SECTION[subTab];
  const activeHasData =
    activeSection == null
      ? false
      : sectionHasData(activeSection, {
          telemetry,
          hierarchy,
          rfcs,
          treasury,
          sprints,
          releases,
        });

  // The open tab, for its panel label and its provenance sentence. `find`
  // rather than an index because the list is the single declaration of the tabs
  // and noUncheckedIndexedAccess makes an index read possibly-undefined.
  const activeTab = WAR_ROOM_TABS.find((tab) => tab.id === subTab);
  // PageTabs counts are numbers, so the "only when the server sent one"
  // decision stays in `tabBadge` and only its numeric form travels here.
  const tabItems = WAR_ROOM_TABS.map((tab) => {
    const badge = tabBadge(tab.id, telemetry);
    const count = badge === null ? null : Number(badge);
    return {
      id: tab.id,
      label: tab.label,
      count: count !== null && Number.isFinite(count) ? count : null,
    };
  });
  // Narrow PageTabs' string selection back to the tab union without a cast.
  const selectTab = (id: string) => {
    const next = WAR_ROOM_TABS.find((tab) => tab.id === id);
    if (next) setSubTab(next.id);
  };
  const previewTitleId = React.useId();

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="War Room"
          eyebrow="Enterprise preview"
          description="One measured surface (live coordination) beside five synthetic enterprise previews, each with its own read state."
          actions={
            <div className="flex items-center gap-2">
              <Btn
                variant="primary"
                onClick={() => void handleHeartbeat()}
                disabled={actionLoading}
              >
                <Activity
                  className={`size-3.5 ${actionLoading ? "animate-spin" : "animate-pulse text-agent-status-online"}`}
                />
                Step Heartbeat Cycle
              </Btn>
              <Btn variant="ghost" onClick={() => void loadAll()} disabled={loading}>
                <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} /> Refresh
              </Btn>
            </div>
          }
          tabs={
            <PageTabs
              aria-label="War Room domains"
              items={tabItems}
              value={subTab}
              onChange={selectTab}
            />
          }
        />

        <Notice
          tone="warn"
          message="Synthetic enterprise telemetry, task progress, scores, and signatures are preview evidence only, not measured execution, security verification, or release authorization. Production promotion is unavailable."
        />

        <p className="text-xs text-muted-foreground">
          measured = live execution · preview = synthetic enterprise model
        </p>

        {actionError && (
          <ErrorBox
            message={actionError.message}
            onRetry={actionError.retry}
            onDismiss={() => setActionError(null)}
          />
        )}

        {/* A telemetry read that failed stays loud even though its cards are now
            collapsed: the collapsed strip can only say *that* no payload arrived,
            never why — and "the preview did not answer" and "there is no preview"
            lead to opposite conclusions about the Gateway. */}
        {sectionErrors.telemetry && !telemetry && (
          <ErrorBox
            message={`${sectionErrorTitle("telemetry")} — ${sectionErrors.telemetry}`}
            onRetry={() => void loadAll()}
          />
        )}

        {/* Preview telemetry, collapsed by default.

            These six cards are synthetic. They used to render *above* the tab bar,
            which put the least honest numbers on the surface into the header slot
            even though `coordination` — the tab actually open beneath them — is the
            only one that reads live execution. Collapsed, the strip still discloses
            what it is, and every card stays one click away.

            Expansion is the operator's choice and never automatic: a strip that
            opened itself when telemetry arrived would change height underneath
            them between renders, which is how a closed panel comes to be read as
            an open one. */}
        <section
          aria-labelledby={previewTitleId}
          className="rounded-xl border border-agent-status-attention/30 bg-agent-status-attention/5"
        >
          <div className="flex flex-wrap items-center gap-2 px-3 py-2">
            <AlertTriangle className="size-3.5 shrink-0 text-agent-status-attention" />
            <h2 id={previewTitleId} className="text-xs font-semibold text-agent-status-attention">
              Preview telemetry
            </h2>
            <span className="text-xs font-medium text-agent-status-attention/80">
              {telemetryStripProvenance(telemetry != null)}
            </span>
            <button
              type="button"
              onClick={() => setPreviewOpen((open) => !open)}
              aria-expanded={previewOpen}
              className="ml-auto inline-flex shrink-0 items-center gap-1 rounded-lg px-2 py-1 text-xs font-bold uppercase tracking-wider text-agent-status-attention/80 transition-colors hover:bg-agent-status-attention/10"
            >
              {previewOpen ? "hide preview" : "show preview"}
              <Layers
                className={`size-3 transition-transform ${previewOpen ? "rotate-180" : ""}`}
              />
            </button>
          </div>

          {previewOpen &&
            (telemetry ? (
              <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-2 p-2 pt-0">
                <StatCard
                  label="Heartbeat Cycle"
                  value={`#${telemetry.heartbeat_cycle}`}
                  sub={`Uptime: ${Math.round(telemetry.uptime_seconds)}s`}
                />
                <StatCard
                  label="System Latency (p95)"
                  value={
                    telemetry.system_latency_p95_ms == null
                      ? "not recorded"
                      : `${telemetry.system_latency_p95_ms}ms`
                  }
                  sub={
                    telemetry.system_latency_p95_ms == null
                      ? "No latency profile recorded yet"
                      : "Synthetic preview; not measured latency"
                  }
                />
                <StatCard
                  label="Security Posture"
                  value={
                    telemetry.security_posture_score == null
                      ? "No scan"
                      : `${telemetry.security_posture_score}%`
                  }
                  sub="Synthetic preview; not a security audit"
                />
                <StatCard
                  label="Holdout Benchmark"
                  value={
                    telemetry.holdout_pass_rate_percent == null
                      ? "No active release"
                      : `${telemetry.holdout_pass_rate_percent}%`
                  }
                  sub="Synthetic preview; no release verified"
                />
                <StatCard
                  label="Treasury Burn Rate"
                  value={`${Math.round(telemetry.treasury_overall_burn_rate_tpm)} TPM`}
                  sub={
                    telemetry.treasury_circuit_breakers_tripped > 0
                      ? "Circuit Breaker Active"
                      : "Nominal Budget"
                  }
                />
                <StatCard
                  label="Autonomous Recovery"
                  value={(telemetry.stagnation_recovery_status || "nominal").toUpperCase()}
                  sub="Perpetual Keel Watchdog"
                />
              </div>
            ) : (
              <p className="px-3 pb-2.5 text-xs text-muted-foreground">
                No telemetry payload arrived, so there is no preview metric to show.
              </p>
            ))}
        </section>

        <div role="tabpanel" aria-label={activeTab?.label ?? subTab} className="space-y-4">
          <div className="flex flex-wrap items-center gap-2 text-xs">
            {activeTab && (
              <>
                <Badge tone={provenanceTone(activeTab.provenance)}>
                  {activeTab.provenanceLabel}
                </Badge>
                <span className="text-muted-foreground">{activeTab.provenanceHint}</span>
              </>
            )}
            {activeSection && sectionErrors[activeSection] != null && (
              <Badge tone="red">unread</Badge>
            )}
          </div>

          {subTab === "coordination" && (
            <GroupCoordinationPanel room={liveRoom} onRoomChange={setLiveRoom} />
          )}

          {/* Three states, three renderings, for whichever preview tab is open.
          Before this block they collapsed into one blank panel: a 404, a slow
          read and a treasury with genuinely no rows all produced identical
          whitespace, so "there is nothing" and "we do not know" were the same
          picture. When the section *does* have data only the warning renders,
          and the body below keeps the last confirmed read. */}
          {activeSection && (
            <SectionStatus
              section={activeSection}
              error={sectionErrors[activeSection] ?? null}
              loading={loading}
              hasData={activeHasData}
              onRetry={() => void loadAll()}
            />
          )}

          {subTab !== "coordination" ? (
            <>
              {/* TAB 1: C-Suite & Org Tree */}
              {subTab === "org_chart" && hierarchy && (
                <div className="space-y-6">
                  {/* The hierarchy the Gateway actually serves: a flat chief
                  roster with each role's reporting line and standing
                  authority. The richer org tree below is optional. */}
                  {chiefs.length > 0 && (
                    <PanelSection
                      title={`C-Suite Roster (${chiefs.length})`}
                      icon={<Sparkles className="size-4 text-agent-status-attention" />}
                    >
                      {typeof hierarchy.sane === "boolean" && (
                        <div className="flex flex-wrap items-center gap-2">
                          <Badge tone={hierarchy.sane ? "green" : "red"}>
                            {hierarchy.sane ? "hierarchy sane" : "hierarchy not sane"}
                          </Badge>
                          <span className="text-xs text-muted-foreground">
                            The Gateway's structural verdict on the chain of command.
                          </span>
                        </div>
                      )}
                      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
                        {chiefs.map((chief) => (
                          <div
                            key={chief.chief}
                            className="rounded-xl border border-primary/30 bg-card p-3.5 elev-1 space-y-2"
                          >
                            <div className="flex items-start justify-between">
                              <p className="font-semibold text-xs text-foreground uppercase">
                                {chief.chief}
                              </p>
                              <Badge tone={chief.may_act_alone ? "green" : "gray"}>
                                {chief.may_act_alone ? "may act alone" : "needs sign-off"}
                              </Badge>
                            </div>
                            <p className="text-xs text-muted-foreground">
                              {chief.reports_to
                                ? `Reports to ${chief.reports_to}`
                                : "Top of the org"}
                            </p>
                          </div>
                        ))}
                      </div>
                    </PanelSection>
                  )}

                  {/* C-Suite Leadership Swarm (richer org-tree payload) */}
                  {csuite.length > 0 && (
                    <PanelSection
                      title="C-Suite Autonomous Leadership Swarm"
                      icon={<Sparkles className="size-4 text-agent-status-attention" />}
                    >
                      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
                        {csuite.map((leader) => (
                          <div
                            key={leader.node_id}
                            className="rounded-xl border border-primary/30 bg-card p-3.5 elev-1 space-y-2 relative overflow-hidden"
                          >
                            <div className="flex items-start justify-between">
                              <div>
                                <p className="font-semibold text-xs text-foreground">
                                  {leader.title}
                                </p>
                                <p className="text-xs font-mono text-primary">{leader.bot_name}</p>
                              </div>
                              <Badge tone="indigo">{leader.contract.clearance}</Badge>
                            </div>
                            <div className="flex flex-wrap gap-1 mt-1">
                              {leader.contract.decision_authority.map((auth) => (
                                <span
                                  key={auth}
                                  className="text-xs px-1.5 py-0.5 rounded bg-primary/10 text-primary font-mono"
                                >
                                  {auth}
                                </span>
                              ))}
                            </div>
                          </div>
                        ))}
                      </div>
                    </PanelSection>
                  )}

                  {/* Synthesized Departments Tree (richer org-tree payload) */}
                  {departments.length > 0 && (
                    <PanelSection
                      title="Synthesized Sub-Departments & Specialist Workforce"
                      icon={<Layers className="size-4 text-agent-status-online" />}
                    >
                      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                        {departments.map((dept) => (
                          <div
                            key={dept.dept_id}
                            className="rounded-xl border border-border/80 bg-card p-4 space-y-3"
                          >
                            <div className="flex items-center justify-between border-b border-border/50 pb-2">
                              <div>
                                <h4 className="font-semibold text-xs text-foreground">
                                  {dept.name}
                                </h4>
                                <p className="text-xs text-muted-foreground">
                                  Lead:{" "}
                                  <span className="font-mono text-foreground">
                                    {dept.lead_bot_name}
                                  </span>{" "}
                                  ({dept.lead_title})
                                </p>
                              </div>
                              <Badge tone={dept.circuit_breaker_active ? "amber" : "green"}>
                                {dept.circuit_breaker_active ? "Throttled" : "Nominal"}
                              </Badge>
                            </div>

                            {/* Department Capabilities */}
                            <div className="space-y-1">
                              <span className="text-xs text-muted-foreground uppercase font-bold tracking-wider">
                                Department Capabilities
                              </span>
                              <div className="flex flex-wrap gap-1">
                                {dept.capabilities.map((cap) => (
                                  <span
                                    key={cap}
                                    className="text-xs px-2 py-0.5 rounded-full bg-muted text-muted-foreground font-mono"
                                  >
                                    {cap}
                                  </span>
                                ))}
                              </div>
                            </div>

                            {/* Specialist Workers Reporting Tree */}
                            <div className="space-y-1.5 pt-1">
                              <span className="text-xs text-muted-foreground uppercase font-bold tracking-wider">
                                Reporting Workforce ({dept.workers.length})
                              </span>
                              <div className="space-y-1">
                                {dept.workers.map((worker) => (
                                  <div
                                    key={worker.node_id}
                                    className="flex items-center justify-between rounded-lg bg-muted/40 px-2.5 py-1.5 text-xs"
                                  >
                                    <div className="flex items-center gap-2">
                                      <span className="size-1.5 rounded-full bg-agent-status-online" />
                                      <span className="font-medium text-xs text-foreground">
                                        {worker.title}
                                      </span>
                                      <span className="font-mono text-xs text-muted-foreground">
                                        ({worker.bot_name})
                                      </span>
                                    </div>
                                    <div className="flex items-center gap-1">
                                      {worker.contract.capabilities.slice(0, 2).map((c) => (
                                        <span
                                          key={c}
                                          className="text-xs px-1 rounded bg-muted text-muted-foreground"
                                        >
                                          {c}
                                        </span>
                                      ))}
                                      {/* The two shown were presented as the whole
                                    contract. The count of the rest is now on
                                    screen and the full list is in the tooltip —
                                    the same disclosure held_paths already makes. */}
                                      {worker.contract.capabilities.length > 2 && (
                                        <span
                                          className="text-xs px-1 rounded bg-muted text-muted-foreground/70"
                                          title={worker.contract.capabilities.join(", ")}
                                        >
                                          +{worker.contract.capabilities.length - 2} more
                                        </span>
                                      )}
                                    </div>
                                  </div>
                                ))}
                              </div>
                            </div>
                          </div>
                        ))}
                      </div>
                    </PanelSection>
                  )}
                </div>
              )}
              {subTab === "org_chart" && !hierarchy && sectionErrors.hierarchy == null && (
                <EmptyState
                  title={sectionEmptyTitle("hierarchy")}
                  hint="The Gateway returned no hierarchy payload, so there is no roster to draw."
                />
              )}

              {/* TAB 2: RFC Blackboard & Epistemic Debate */}
              {subTab === "rfcs" && (
                <div className="space-y-4">
                  <div className="flex items-center justify-between">
                    <p className="text-xs text-muted-foreground">
                      Cross-department Request For Comments gating protocol with epistemic debate
                      consensus.
                    </p>
                    <Btn variant="primary" onClick={() => setShowRfcModal(true)}>
                      <FileCode className="size-3.5" /> Propose New RFC
                    </Btn>
                  </div>

                  {showRfcModal && (
                    <div className="rounded-xl border border-primary/40 bg-card p-4 space-y-3">
                      <h4 className="text-xs font-semibold text-foreground">
                        Propose Cross-Department RFC
                      </h4>
                      <form onSubmit={(e) => void handleCreateRfc(e)} className="space-y-2">
                        <input
                          type="text"
                          aria-label="RFC title"
                          placeholder="RFC Title (e.g. RFC-003: Distributed Vector Indexing)"
                          value={newRfcTitle}
                          onChange={(e) => setNewRfcTitle(e.target.value)}
                          className="w-full rounded-lg border border-border bg-background px-3 py-1.5 text-xs text-foreground focus:outline-none focus:ring-1 focus:ring-primary"
                        />
                        <textarea
                          rows={3}
                          aria-label="Technical proposal and rationale"
                          placeholder="Technical Proposal & Rationale..."
                          value={newRfcProposal}
                          onChange={(e) => setNewRfcProposal(e.target.value)}
                          className="w-full rounded-lg border border-border bg-background px-3 py-1.5 text-xs text-foreground focus:outline-none focus:ring-1 focus:ring-primary"
                        />
                        <div className="flex justify-end gap-2">
                          <Btn variant="ghost" onClick={() => setShowRfcModal(false)}>
                            Cancel
                          </Btn>
                          <Btn variant="primary" type="submit" disabled={actionLoading}>
                            Submit Proposal
                          </Btn>
                        </div>
                      </form>
                    </div>
                  )}

                  <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
                    {/* RFC List */}
                    <PanelSection title={`Blackboard Proposals (${rfcs.length})`}>
                      <div className="space-y-2">
                        {rfcs.map((rfc) => (
                          <button
                            key={rfc.rfc_id}
                            type="button"
                            onClick={() => setSelectedRfcId(rfc.rfc_id)}
                            className={`w-full text-left rounded-xl border p-3 transition-colors ${
                              selectedRfcId === rfc.rfc_id
                                ? "border-primary bg-primary/5 elev-1"
                                : "border-border/60 bg-card hover:border-border"
                            }`}
                          >
                            <div className="flex items-center justify-between mb-1">
                              <span className="font-mono text-xs text-muted-foreground">
                                {rfc.rfc_id}
                              </span>
                              <Badge
                                tone={
                                  rfc.gating_passed
                                    ? "green"
                                    : rfc.status === "debating"
                                      ? "amber"
                                      : "gray"
                                }
                              >
                                {rfc.status.toUpperCase()}
                              </Badge>
                            </div>
                            <p className="font-semibold text-xs text-foreground line-clamp-1">
                              {rfc.title}
                            </p>
                            <p className="text-xs text-muted-foreground line-clamp-2 mt-1">
                              {rfc.summary}
                            </p>
                            <div className="flex items-center justify-between mt-2 pt-2 border-t border-border/40 text-xs text-muted-foreground">
                              <span>Author: {rfc.author_bot}</span>
                              <span>
                                Consensus:{" "}
                                {typeof rfc.consensus_score === "number" &&
                                Number.isFinite(rfc.consensus_score)
                                  ? `${(rfc.consensus_score * 100).toFixed(0)}%`
                                  : "—"}
                              </span>
                            </div>
                          </button>
                        ))}
                      </div>
                    </PanelSection>

                    {/* Selected RFC Detail & Debate */}
                    <PanelSection title="Selected proposal & debate" className="md:col-span-2">
                      <div className="rounded-xl border border-border/70 bg-card p-4 space-y-4">
                        {selectedRfc ? (
                          <>
                            <div className="border-b border-border/50 pb-3">
                              <div className="flex items-center justify-between">
                                <h3 className="text-sm font-bold text-foreground">
                                  {selectedRfc.title}
                                </h3>
                                <Badge tone={selectedRfc.gating_passed ? "green" : "amber"}>
                                  Consensus:{" "}
                                  {typeof selectedRfc.consensus_score === "number" &&
                                  Number.isFinite(selectedRfc.consensus_score)
                                    ? `${(selectedRfc.consensus_score * 100).toFixed(0)}%`
                                    : "—"}
                                </Badge>
                              </div>
                              <p className="text-xs text-muted-foreground mt-1">
                                Author:{" "}
                                <span className="font-mono text-foreground">
                                  {selectedRfc.author_bot}
                                </span>{" "}
                                ({selectedRfc.department})
                              </p>
                              <div className="mt-2 rounded-lg bg-muted/50 p-2.5 text-xs text-foreground">
                                {selectedRfc.proposal_content}
                              </div>
                            </div>

                            {/* Gating Status */}
                            <div className="rounded-lg border border-border/60 bg-muted/20 p-3 space-y-1">
                              <div className="flex items-center gap-2">
                                {selectedRfc.gating_passed ? (
                                  <CheckCircle2 className="size-4 text-agent-status-online" />
                                ) : (
                                  <AlertTriangle className="size-4 text-agent-status-attention" />
                                )}
                                <span className="text-xs font-semibold">
                                  {selectedRfc.gating_passed
                                    ? "Consensus Gating PASSED"
                                    : "Consensus Gating PENDING"}
                                </span>
                              </div>
                              <p className="text-xs text-muted-foreground">
                                {selectedRfc.gating_reason}
                              </p>
                            </div>

                            {/* Multi-Agent Reviews */}
                            <div className="space-y-2">
                              <h4 className="text-xs font-bold uppercase tracking-wider text-muted-foreground">
                                Multi-Agent Reviews ({selectedRfc.reviews.length})
                              </h4>
                              <div className="space-y-1.5">
                                {selectedRfc.reviews.map((rev) => (
                                  <div
                                    key={rev.review_id}
                                    className="rounded-lg border border-border/50 bg-muted/30 p-2 text-xs space-y-1"
                                  >
                                    <div className="flex items-center justify-between">
                                      <span className="font-medium text-foreground">
                                        {rev.reviewer_bot} ({rev.department})
                                      </span>
                                      <Badge
                                        tone={
                                          rev.verdict === "approve"
                                            ? "green"
                                            : rev.verdict === "amend"
                                              ? "amber"
                                              : "red"
                                        }
                                      >
                                        {rev.verdict.toUpperCase()} (
                                        {typeof rev.epistemic_confidence === "number" &&
                                        Number.isFinite(rev.epistemic_confidence)
                                          ? `${(rev.epistemic_confidence * 100).toFixed(0)}% conf`
                                          : "conf n/a"}
                                        )
                                      </Badge>
                                    </div>
                                    <p className="text-xs text-muted-foreground">{rev.argument}</p>
                                  </div>
                                ))}
                              </div>
                            </div>

                            {/* Epistemic Debate Thread */}
                            <div className="space-y-2">
                              <h4 className="text-xs font-bold uppercase tracking-wider text-muted-foreground">
                                Epistemic Debate Thread ({selectedRfc.debate_thread.length})
                              </h4>
                              <div className="space-y-2">
                                {selectedRfc.debate_thread.map((arg) => (
                                  <div
                                    key={arg.argument_id}
                                    className="rounded-lg border border-border/50 bg-card p-2.5 text-xs space-y-1"
                                  >
                                    <div className="flex items-center justify-between">
                                      <span className="font-semibold text-foreground">
                                        {arg.speaker_bot} ({arg.department})
                                      </span>
                                      <Badge
                                        tone={
                                          arg.stance === "pro"
                                            ? "green"
                                            : arg.stance === "con"
                                              ? "red"
                                              : "indigo"
                                        }
                                      >
                                        {arg.stance.toUpperCase()}
                                      </Badge>
                                    </div>
                                    <p className="text-xs font-medium text-foreground">
                                      {arg.claim}
                                    </p>
                                    {arg.evidence && (
                                      <p className="text-xs text-muted-foreground bg-muted/40 p-1.5 rounded font-mono">
                                        Evidence: {arg.evidence}
                                      </p>
                                    )}
                                  </div>
                                ))}
                              </div>
                            </div>
                          </>
                        ) : (
                          <EmptyState
                            title="Select an RFC"
                            hint="Choose a proposal from the blackboard to view debate."
                          />
                        )}
                      </div>
                    </PanelSection>
                  </div>
                </div>
              )}

              {/* TAB 3: Fiscal Treasury */}
              {subTab === "treasury" && treasury && (
                <div className="space-y-6">
                  <PanelSection title="Treasury overview">
                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
                      <StatCard
                        label="Total Allocated"
                        value={`${(treasury.total_allocated_tokens / 1000).toFixed(0)}k`}
                        sub="Capital tokens"
                      />
                      <StatCard
                        label="Total Spent"
                        value={`${(treasury.total_spent_tokens / 1000).toFixed(0)}k`}
                        sub="Consumed"
                      />
                      <StatCard
                        label="Current Balance"
                        value={`${(treasury.total_balance_tokens / 1000).toFixed(0)}k`}
                        sub="Reserve"
                      />
                      <StatCard
                        label="ROI Velocity"
                        value={`${treasury.average_roi_velocity}x`}
                        sub="Tasks / 10k tokens"
                      />
                    </div>
                  </PanelSection>

                  <PanelSection
                    title="Department Token Burn & Circuit Breaker Controls"
                    icon={<Flame className="size-4 text-agent-accent-5" />}
                  >
                    <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                      {treasury.departments.map((dept) => {
                        const pctSpent = Math.max(
                          0,
                          Math.min(
                            100,
                            Math.round(
                              (dept.spent_tokens / Math.max(1, dept.allocated_tokens)) * 100,
                            ),
                          ),
                        );
                        return (
                          <div
                            key={dept.dept_id}
                            className={`rounded-xl border p-4 space-y-3 ${
                              dept.circuit_breaker_active
                                ? "border-destructive bg-destructive/5"
                                : "border-border/70 bg-card"
                            }`}
                          >
                            <div className="flex items-center justify-between">
                              <div>
                                <h4 className="font-semibold text-xs text-foreground">
                                  {dept.department_name}
                                </h4>
                                <p className="text-xs font-mono text-muted-foreground">
                                  {dept.dept_id}
                                </p>
                              </div>
                              <Badge tone={dept.circuit_breaker_active ? "red" : "green"}>
                                {dept.circuit_breaker_active
                                  ? "CIRCUIT BREAKER TRIPPED"
                                  : "NOMINAL"}
                              </Badge>
                            </div>

                            {/* Progress Bar */}
                            <div className="space-y-1">
                              <div className="flex justify-between text-xs text-muted-foreground">
                                <span>Consumed: {dept.spent_tokens.toLocaleString()} tokens</span>
                                <span>{pctSpent}%</span>
                              </div>
                              <div className="h-2 rounded-full bg-muted overflow-hidden">
                                <div
                                  className={`h-full rounded-full ${
                                    dept.circuit_breaker_active
                                      ? "bg-destructive"
                                      : pctSpent > 80
                                        ? "bg-agent-status-attention"
                                        : "bg-primary"
                                  }`}
                                  style={{ width: `${pctSpent}%` }}
                                />
                              </div>
                            </div>

                            <div className="grid grid-cols-2 gap-2 text-xs pt-1">
                              <div className="rounded-lg bg-muted/40 p-2">
                                <span className="text-xs text-muted-foreground block">
                                  Burn Rate
                                </span>
                                <span className="font-semibold font-mono">
                                  {dept.burn_rate_tpm} TPM
                                </span>
                              </div>
                              <div className="rounded-lg bg-muted/40 p-2">
                                <span className="text-xs text-muted-foreground block">
                                  ROI Velocity
                                </span>
                                <span className="font-semibold font-mono">
                                  {dept.roi_velocity}x
                                </span>
                              </div>
                            </div>

                            {dept.circuit_breaker_active && (
                              <Btn
                                variant="primary"
                                className="w-full"
                                onClick={() => void handleResetCircuitBreaker(dept.dept_id)}
                                disabled={actionLoading}
                              >
                                Reset Circuit Breaker
                              </Btn>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </PanelSection>
                </div>
              )}

              {/* TAB 4: Mission-to-Sprint DAG */}
              {subTab === "missions" && (
                <div className="space-y-4">
                  <div className="flex items-center justify-between">
                    <p className="text-xs text-muted-foreground">
                      Strategic Mission decomposed into Epics, Technical Specs, and Dynamic
                      Topological DAG Sprints.
                    </p>
                  </div>

                  {sprints.map((sprint) => (
                    <div
                      key={sprint.sprint_id}
                      className="rounded-xl border border-border/70 bg-card p-4 space-y-4"
                    >
                      <div className="flex items-center justify-between border-b border-border/50 pb-3">
                        <div>
                          <h4 className="font-bold text-xs text-foreground">{sprint.title}</h4>
                          <p className="text-xs text-muted-foreground">
                            Sprint ID: {sprint.sprint_id}
                          </p>
                        </div>
                        <div className="flex items-center gap-3">
                          <div className="text-right">
                            <span className="text-xs font-bold">{sprint.progress_percent}%</span>
                            <span className="text-xs text-muted-foreground block">Completion</span>
                          </div>
                          <Btn
                            variant="primary"
                            onClick={() => void handleStepDAG(sprint.sprint_id)}
                            disabled={actionLoading}
                          >
                            <Play className="size-3.5" /> Step Sprint DAG
                          </Btn>
                        </div>
                      </div>

                      {/* DAG Tasks with Topological Layers */}
                      <div className="space-y-3">
                        <h5 className="text-xs font-bold uppercase tracking-wider text-muted-foreground">
                          Dynamic DAG Tasks ({sprint.tasks.length})
                        </h5>
                        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-2.5">
                          {sprint.tasks.map((task) => (
                            <div
                              key={task.task_id}
                              className={`rounded-xl border p-3 space-y-2 text-xs transition-colors ${
                                task.status === "completed"
                                  ? "border-agent-status-online/40 bg-agent-status-online/5"
                                  : "border-border/60 bg-muted/20"
                              }`}
                            >
                              <div className="flex items-center justify-between">
                                <span className="font-semibold text-foreground line-clamp-1">
                                  {task.title}
                                </span>
                                <Badge tone={task.status === "completed" ? "green" : "gray"}>
                                  {task.status.toUpperCase()}
                                </Badge>
                              </div>
                              <p className="text-xs text-muted-foreground font-mono">
                                Assigned: {task.assigned_bot} ({task.department})
                              </p>
                              {task.dependencies.length > 0 && (
                                <p className="text-xs text-muted-foreground">
                                  Deps: {task.dependencies.length} task(s)
                                </p>
                              )}
                              {task.definition_of_done.length > 0 && (
                                <div className="pt-1 border-t border-border/30">
                                  <span className="text-xs text-muted-foreground font-bold uppercase">
                                    DoD:
                                  </span>
                                  <p className="text-xs text-muted-foreground line-clamp-1">
                                    {task.definition_of_done[0]}
                                  </p>
                                </div>
                              )}
                            </div>
                          ))}
                        </div>
                      </div>
                    </div>
                  ))}
                </div>
              )}

              {/* TAB 5: Quality Council & Releases */}
              {subTab === "council" && (
                <div className="space-y-4">
                  <p className="text-xs text-muted-foreground">
                    Preview signature records and synthetic benchmark scores do not verify a
                    release. Measured evidence and a durable lifecycle API are required before
                    promotion can be enabled.
                  </p>

                  <div className="grid grid-cols-1 gap-4">
                    {releases.map((rel) => {
                      const hasCTO = rel.signatures.some((s) => s.signatory_role === "CTO_ARCH");
                      const hasSWE = rel.signatures.some(
                        (s) => s.signatory_role === "SWE_BENCHMARK",
                      );
                      const hasCISO = rel.signatures.some((s) => s.signatory_role === "CISO_ASTRA");
                      const readyToPromote = rel.status === "multi_sig_verified";

                      return (
                        <div
                          key={rel.release_id}
                          className="rounded-xl border border-border/80 bg-card p-4 space-y-4"
                        >
                          <div className="flex items-center justify-between border-b border-border/50 pb-3">
                            <div>
                              <div className="flex items-center gap-2">
                                <h4 className="font-bold text-sm text-foreground">{rel.version}</h4>
                                <span className="text-xs text-muted-foreground">
                                  ({rel.component})
                                </span>
                                <Badge tone="gray">
                                  Preview: {rel.status.replaceAll("_", " ").toUpperCase()}
                                </Badge>
                              </div>
                              <p className="text-xs text-muted-foreground mt-0.5">
                                {rel.description}
                              </p>
                            </div>
                            {readyToPromote && (
                              <Btn
                                variant="primary"
                                disabled
                                title="Unavailable: measured backend evidence and a durable promotion API are required"
                              >
                                <Sparkles className="size-3.5" /> Promotion unavailable
                              </Btn>
                            )}
                          </div>

                          {/* 3 Cryptographic Signatures Seals */}
                          <div>
                            <span className="text-xs font-bold uppercase tracking-wider text-muted-foreground block mb-2">
                              Preview Signature Records (not cryptographic proof)
                            </span>
                            <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                              {/* 1. Lead Architect CTO */}
                              <div
                                className={`rounded-xl border p-3 space-y-2 text-xs ${
                                  hasCTO
                                    ? "border-agent-status-online/40 bg-agent-status-online/5"
                                    : "border-border/60 bg-muted/20"
                                }`}
                              >
                                <div className="flex items-center justify-between">
                                  <span className="font-semibold text-foreground">
                                    1. Lead Architect Sign-off
                                  </span>
                                  <Badge tone={hasCTO ? "green" : "gray"}>
                                    {hasCTO ? "SIGNED" : "PENDING"}
                                  </Badge>
                                </div>
                                <p className="text-xs text-muted-foreground">
                                  CTO_ARCH attestation
                                </p>
                                {!hasCTO && (
                                  <Btn
                                    variant="ghost"
                                    className="w-full text-xs"
                                    onClick={() =>
                                      void handleSign(rel.release_id, "CTO_ARCH", "bot-cto")
                                    }
                                    disabled={actionLoading}
                                  >
                                    Sign as Lead Architect
                                  </Btn>
                                )}
                              </div>

                              {/* 2. SWE Benchmark */}
                              <div
                                className={`rounded-xl border p-3 space-y-2 text-xs ${
                                  hasSWE
                                    ? "border-agent-status-online/40 bg-agent-status-online/5"
                                    : "border-border/60 bg-muted/20"
                                }`}
                              >
                                <div className="flex items-center justify-between">
                                  <span className="font-semibold text-foreground">
                                    2. SWE Holdout Benchmark
                                  </span>
                                  <Badge tone={hasSWE ? "green" : "gray"}>
                                    {hasSWE ? `${rel.holdout_benchmark_score}%` : "PENDING"}
                                  </Badge>
                                </div>
                                <p className="text-xs text-muted-foreground">
                                  Holdout suite score &gt;= 90%
                                </p>
                                {!hasSWE && (
                                  <Btn
                                    variant="ghost"
                                    className="w-full text-xs"
                                    onClick={() => void handleRunBenchmark(rel.release_id)}
                                    disabled={actionLoading}
                                  >
                                    Run Holdout Benchmark
                                  </Btn>
                                )}
                              </div>

                              {/* 3. CISO Astra Security */}
                              <div
                                className={`rounded-xl border p-3 space-y-2 text-xs ${
                                  hasCISO
                                    ? "border-agent-status-online/40 bg-agent-status-online/5"
                                    : "border-border/60 bg-muted/20"
                                }`}
                              >
                                <div className="flex items-center justify-between">
                                  <span className="font-semibold text-foreground">
                                    3. Security & AST Audit
                                  </span>
                                  <Badge tone={hasCISO ? "green" : "gray"}>
                                    {hasCISO ? "SIGNED" : "PENDING"}
                                  </Badge>
                                </div>
                                <p className="text-xs text-muted-foreground">
                                  CISO_ASTRA attestation
                                </p>
                                {!hasCISO && (
                                  <Btn
                                    variant="ghost"
                                    className="w-full text-xs"
                                    onClick={() =>
                                      void handleSign(rel.release_id, "CISO_ASTRA", "bot-ciso")
                                    }
                                    disabled={actionLoading}
                                  >
                                    Sign as Quality & Security Director
                                  </Btn>
                                )}
                              </div>
                            </div>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}
            </>
          ) : null}
        </div>
      </div>
    </div>
  );
}

/**
 * The status of whichever preview tab is open, resolved to one of four
 * mutually exclusive renderings.
 *
 * The ordering is the whole point: a failed read is checked before "has data",
 * because a section that answered before and failed now must show *both* the
 * failure and its last good read — never just the data (which would hide that
 * the newest attempt failed) and never just the failure (which would throw
 * away a treasury the server already gave us).
 */
function SectionStatus(props: {
  section: WarRoomSectionKey;
  error: string | null;
  loading: boolean;
  hasData: boolean;
  onRetry: () => void;
}) {
  const { section, error, loading, hasData } = props;

  // A section that answered before and failed now keeps its last good read:
  // the warning says the panel may be stale instead of replacing it.
  if (hasData) {
    return error ? (
      <Notice
        tone="warn"
        message={`${sectionErrorTitle(section)} — ${error}. The panel below is the last read that succeeded, so it may be out of date.`}
      />
    ) : null;
  }

  return (
    <StateBoundary
      error={error === null ? null : `${sectionErrorTitle(section)} — ${error}`}
      loading={loading}
      empty={!loading}
      emptyState={
        <EmptyState
          title={sectionEmptyTitle(section)}
          hint="The Gateway answered this read successfully and reported nothing to show."
        />
      }
      skeleton={<SkeletonList rows={6} />}
      onRetry={props.onRetry}
    >
      {null}
    </StateBoundary>
  );
}
