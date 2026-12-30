"use client";
import {
  Brain,
  CheckCircle2,
  Moon,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Trash2,
  Zap,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  inputCls,
  Notice,
  SkeletonList,
  StatCard,
} from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  addFact,
  addSemanticBelief,
  addWorkingMemory,
  type CognitiveOverview,
  type ConsolidationResult,
  clearBlackboardSection,
  clearWorkingMemory,
  corroborateSubstrateRecord,
  deleteFact,
  deleteProceduralSkill,
  deleteSemanticBelief,
  exportSubstrateBundle,
  fetchBlackboardSection,
  fetchCognitiveOverview,
  fetchDueIntentions,
  fetchLifecycleWatermark,
  fetchMemory,
  fetchMemoryStatus,
  fetchParametricRegistry,
  fetchProceduralSkills,
  fetchProspectiveMemory,
  fetchSemanticConflictEvidence,
  fetchSemanticGraph,
  fetchSubstrateDetail,
  fetchSubstrateRecords,
  fetchWorkingMemory,
  forgetSubstrateRecord,
  importSubstrateBundle,
  type LifecycleWatermark,
  type MemoryFact,
  type MemoryStatus,
  type ParametricRegistryItem,
  type ProceduralSkillItem,
  type ProspectiveMemoryItem,
  postBlackboardEntry,
  promoteSensoryFrame,
  type RecallResult,
  type ReconciliationResult,
  recallCognitiveMemory,
  recallSubstrateRecords,
  recordSubstrateOutcome,
  recordSubstrateRecallFeedback,
  registerProceduralSkill,
  reloadMemory,
  rememberSubstrateRecord,
  runSubstrateBenchmark,
  type SemanticConflictEvidence,
  type SemanticEdgeItem,
  type SemanticNodeItem,
  type StrategyBenchmarkReport,
  type SubstrateBlackboardEntry,
  type SubstrateBundle,
  type SubstrateDetail,
  type SubstrateImportReport,
  type SubstrateRecallHit,
  type SubstrateRecord,
  summarizeTierBreakdown,
  transitionProspectiveMemory,
  triggerBeliefReconciliation,
  triggerConsolidation,
  triggerSubstrateLifecyclePass,
  upsertParametricEntry,
  type WorkingMemoryItem,
} from "@/lib/memory";
import { relTime } from "@/lib/time";
import { useNoticeTimer } from "@/lib/use-notice";
import { followVisibility } from "@/lib/visibility";
import { SectionTabPanel } from "./SectionTabPanel";

type ActiveTab =
  "overview" | "recall" | "beliefs" | "skills" | "working" | "facts" | "prospective" | "substrate";

type SubstrateTab = "records" | "write" | "coordination" | "maintenance";

const TAB_LABELS: Record<ActiveTab, string> = {
  overview: "Overview",
  recall: "Recall",
  beliefs: "Semantic Beliefs",
  skills: "Procedural Skills",
  working: "Working Memory",
  facts: "Facts",
  substrate: "Substrate",
  prospective: "Reminders",
};

const TAB_IDS: ActiveTab[] = [
  "overview",
  "recall",
  "beliefs",
  "skills",
  "working",
  "facts",
  "substrate",
  "prospective",
];

const SUBSTRATE_TAB_LABELS: Record<SubstrateTab, string> = {
  records: "Records",
  write: "Write & Recall",
  coordination: "Coordination",
  maintenance: "Maintenance",
};

const SUBSTRATE_TAB_IDS: SubstrateTab[] = ["records", "write", "coordination", "maintenance"];

function countText(value: number | null | undefined): string {
  return typeof value === "number" ? String(value) : "not reported";
}

function boolText(value: boolean | null | undefined): string {
  return value === true ? "on" : value === false ? "off" : "not reported";
}

function tierLabel(tier: string): string {
  return tier.replace(/_/g, " ");
}

function timeText(value: string | null | undefined): string {
  if (!value) return "not reported";
  return relTime(value) ?? value;
}

function semanticTone(state: string): "green" | "blue" | "amber" | "gray" | "red" {
  if (state === "supported") return "green";
  if (state === "asserted") return "blue";
  if (state === "contested") return "amber";
  if (state === "refuted") return "red";
  return "gray";
}

function prospectiveTone(state: string): "blue" | "green" | "gray" | "amber" {
  if (state === "pending") return "blue";
  if (state === "completed") return "green";
  if (state === "cancelled") return "gray";
  return "amber";
}

function MemoryRuntimeCard({
  status,
  error,
}: {
  status: MemoryStatus | null;
  error: string | null;
}) {
  if (error) {
    return (
      <SettingsCard title="Runtime memory settings">
        <div className="space-y-2 py-3">
          <div className="flex items-center gap-2">
            <Brain className="size-4 text-destructive" />
            <Badge tone="red">unavailable</Badge>
          </div>
          <p className="text-xs text-muted-foreground">
            Memory status is unavailable: {error}. Retrieval settings, scope and tier counts are
            unknown — not zero and not healthy.
          </p>
          <p className="text-xs text-muted-foreground">
            To enable it, set{" "}
            <code className="text-foreground">[memory] retrieval_enabled = true</code> in{" "}
            <code className="text-foreground">phoenix.toml</code>, keep the{" "}
            <code className="text-foreground">memory</code> feature reported available by{" "}
            <code className="text-foreground">/api/features</code>, and restart the Gateway.
          </p>
        </div>
      </SettingsCard>
    );
  }
  if (!status) {
    return (
      <SettingsCard title="Runtime memory settings">
        <p className="py-3 text-xs text-muted-foreground">Reading runtime memory settings…</p>
      </SettingsCard>
    );
  }
  const retrievalTone = status.retrieval_enabled === true ? "green" : "gray";
  const tierSummary = summarizeTierBreakdown(status.tiers);
  return (
    <SettingsCard
      title="Runtime memory settings"
      description="What GET /api/memory/status reports about retrieval, scope and retention."
    >
      <SettingsRow label="Retrieval" description="Whether this runtime can retrieve from memory.">
        <Badge
          tone={retrievalTone}
          title="GET /api/memory/status → retrieval_enabled; a missing value stays unknown."
        >
          retrieval {boolText(status.retrieval_enabled)}
        </Badge>
      </SettingsRow>
      <SettingsRow label="Scope">
        <span className="text-xs text-foreground">{status.scope ?? "not reported"}</span>
      </SettingsRow>
      <SettingsRow label="Retrieval limit">
        <span className="text-xs text-foreground">{countText(status.retrieval_limit)}</span>
      </SettingsRow>
      <SettingsRow
        label="Active memory records"
        description="local_items: records the store counted. A different read from the tier breakdown below; the two are never added together."
      >
        <span className="text-xs text-foreground">{countText(status.local_items)}</span>
      </SettingsRow>
      <SettingsRow label="Retention">
        <span className="text-xs text-foreground">
          {status.retention_days === null ? "not reported" : `${status.retention_days} days`}
        </span>
      </SettingsRow>
      <div className="space-y-2 border-t border-border/50 py-3">
        <p className="text-xs font-medium">Memory plugin tier breakdown</p>
        <p className="text-xs text-muted-foreground">
          Tiers the memory plugin consults, as it reported them. A tier absent here was not
          consulted (retrieval disabled or the type unsupported), which is not the same as measured
          zero; legacy rows may be capped. This breakdown is a separate source from the
          active-record count above and is never summed with it.
        </p>
        {status.tiers.length === 0 ? (
          <p className="text-xs text-muted-foreground">
            The plugin listed no tier rows. That is not zero memory — the record count above is a
            different read.
          </p>
        ) : (
          <ul className="flex flex-wrap gap-1.5" aria-label="Memory plugin tier breakdown">
            {status.tiers.map((tier) => (
              <li key={tier.tier}>
                <Badge tone="gray" title={`tier: ${tier.tier}`}>
                  {tierLabel(tier.tier)}: {countText(tier.count)}
                </Badge>
              </li>
            ))}
          </ul>
        )}
        {tierSummary.listed > 0 && (
          <p className="text-xs text-muted-foreground">
            {tierSummary.counted} of {tierSummary.listed} listed tier
            {tierSummary.listed === 1 ? "" : "s"} carried a count
            {tierSummary.uncounted > 0 ? `; ${tierSummary.uncounted} did not` : ""}.
          </p>
        )}
      </div>
      <p className="py-3 text-xs text-muted-foreground">
        This runtime does not report extraction health or L1 capture status. They are not shown as
        green, disabled, or zero.
      </p>
    </SettingsCard>
  );
}

function ConsolidationCard({ result }: { result: ConsolidationResult | null }) {
  return (
    <SettingsCard
      title="Consolidation"
      description="Moves episodic memories at or above the runtime's strength threshold into semantic facts."
    >
      <div className="space-y-2 py-3">
        <div className="flex items-center gap-2">
          <Moon className="size-4 text-agent-accent-2" />
          <span className="text-xs font-semibold">Last run</span>
        </div>
        {result ? (
          <div className="flex flex-wrap gap-2 text-xs">
            <Badge tone="blue">moved {countText(result.moved)}</Badge>
            <Badge tone="gray">scope {result.scope ?? "not reported"}</Badge>
            <Badge tone="gray">{result.facts.length} fact ids returned</Badge>
          </div>
        ) : (
          <p className="text-xs text-muted-foreground">
            No consolidation has run from this view since the page loaded.
          </p>
        )}
      </div>
    </SettingsCard>
  );
}

function ReconciliationCard({
  result,
  evidence,
  evidenceError,
}: {
  result: ReconciliationResult | null;
  evidence: SemanticConflictEvidence[];
  evidenceError: string | null;
}) {
  return (
    <SettingsCard
      title="Reconciliation"
      description="Reconciles conflicting semantic beliefs, expires working memory, and cancels due reminders."
    >
      <div className="space-y-2 py-3">
        <div className="flex items-center gap-2">
          <Sparkles className="size-4 text-agent-status-attention" />
          <span className="text-xs font-semibold">Last run</span>
        </div>
        {result ? (
          <>
            <div className="flex flex-wrap gap-2 text-xs">
              <Badge tone="amber">
                conflicts found {countText(result.conflicts_detected_count)}
              </Badge>
              <Badge tone="blue">conflicts reconciled {countText(result.reconciled_count)}</Badge>
              <Badge tone="gray">expired working {countText(result.expired_working)}</Badge>
              <Badge tone="gray">cleared working {countText(result.cleared_working)}</Badge>
              <Badge tone="amber">
                cancelled intentions {countText(result.cancelled_intentions)}
              </Badge>
            </div>
            {result.details.length > 0 ? (
              <ul
                className="space-y-1 border-t border-border/50 pt-2 text-xs"
                aria-label="Semantic conflicts found"
              >
                {result.details.slice(0, 5).map((conflict, index) => (
                  <li
                    key={`${conflict.first_id ?? index}:${conflict.second_id ?? index}`}
                    className="rounded-lg bg-muted/30 p-2"
                  >
                    <p className="text-foreground">
                      {conflict.n1} ↔ {conflict.n2}
                    </p>
                    <p className="text-muted-foreground">{conflict.reason}</p>
                  </li>
                ))}
                {result.conflicts_truncated === true ? (
                  <li className="text-agent-status-attention">
                    The scan reached its safety limit; run reconciliation again to continue.
                  </li>
                ) : null}
              </ul>
            ) : null}
          </>
        ) : (
          <p className="text-xs text-muted-foreground">
            No reconciliation has run from this view since the page loaded.
          </p>
        )}
      </div>
      <div className="space-y-1 py-3">
        <p className="text-xs font-medium">Saved reconciliation evidence</p>
        {evidenceError ? (
          <p className="text-xs text-agent-status-attention">
            Saved evidence is unavailable: {evidenceError}
          </p>
        ) : evidence.length ? (
          <ul className="space-y-1 text-xs" aria-label="Saved semantic conflict evidence">
            {evidence.slice(0, 5).map((item) => (
              <li key={item.id} className="rounded-lg bg-muted/30 p-2">
                <p className="text-foreground">
                  {item.subject} · {item.predicate} · {item.outcome}
                </p>
                <p className="text-muted-foreground">{item.detail}</p>
                <p className="text-muted-foreground">
                  Records {item.record_a} and {item.record_b}
                </p>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-xs text-muted-foreground">No saved semantic conflict evidence.</p>
        )}
      </div>
    </SettingsCard>
  );
}

export function MemorySection() {
  const [tab, setTab] = useState<ActiveTab>("overview");
  const [substrateTab, setSubstrateTab] = useState<SubstrateTab>("records");

  const [facts, setFacts] = useState<MemoryFact[]>([]);
  const [status, setStatus] = useState<MemoryStatus | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);

  const [cognitive, setCognitive] = useState<CognitiveOverview | null>(null);
  const [workingItems, setWorkingItems] = useState<WorkingMemoryItem[]>([]);
  const [semanticNodes, setSemanticNodes] = useState<SemanticNodeItem[]>([]);
  const [semanticEdges, setSemanticEdges] = useState<SemanticEdgeItem[]>([]);
  const [semanticConflictEvidence, setSemanticConflictEvidence] = useState<
    SemanticConflictEvidence[]
  >([]);
  const [semanticConflictError, setSemanticConflictError] = useState<string | null>(null);
  const [proceduralSkills, setProceduralSkills] = useState<ProceduralSkillItem[]>([]);
  const [prospectiveItems, setProspectiveItems] = useState<ProspectiveMemoryItem[]>([]);

  const [recallQuery, setRecallQuery] = useState("");
  const [recallLimit, setRecallLimit] = useState(6);
  const [recallResult, setRecallResult] = useState<RecallResult | null>(null);
  const [recallError, setRecallError] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);

  const [consolidationResult, setConsolidationResult] = useState<ConsolidationResult | null>(null);
  const [reconciliationResult, setReconciliationResult] = useState<ReconciliationResult | null>(
    null,
  );

  const [draftFact, setDraftFact] = useState("");

  const [draftSub, setDraftSub] = useState("");
  const [draftPred, setDraftPred] = useState("");
  const [draftObj, setDraftObj] = useState("");

  const [draftSkillId, setDraftSkillId] = useState("");
  const [draftSkillTitle, setDraftSkillTitle] = useState("");
  const [draftSkillSteps, setDraftSkillSteps] = useState("");

  const [draftWmTask, setDraftWmTask] = useState("memory-ui");
  const [draftWmKey, setDraftWmKey] = useState("goal");
  const [draftWmValue, setDraftWmValue] = useState("");

  const [loading, setLoading] = useState(true);
  const [actionBusy, setActionBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  type PendingConfirm = {
    title: string;
    description?: string;
    confirmLabel?: string;
    destructive?: boolean;
    run: () => Promise<void>;
  };
  const [pendingConfirm, setPendingConfirm] = useState<PendingConfirm | null>(null);

  const [factsError, setFactsError] = useState<string | null>(null);
  const [overviewError, setOverviewError] = useState<string | null>(null);
  const [workingError, setWorkingError] = useState<string | null>(null);
  const [beliefsError, setBeliefsError] = useState<string | null>(null);
  const [skillsError, setSkillsError] = useState<string | null>(null);
  const [prospectiveError, setProspectiveError] = useState<string | null>(null);

  const [substrateRecords, setSubstrateRecords] = useState<SubstrateRecord[]>([]);
  const [substrateDetail, setSubstrateDetail] = useState<SubstrateDetail | null>(null);
  const [substrateError, setSubstrateError] = useState<string | null>(null);
  // A failed substrate ACTION (write, recall, inspect, maintenance) is not a
  // failed records read. Sharing one state made any action's error repaint the
  // Records card as "Substrate unavailable", which was false.
  const [substrateActionError, setSubstrateActionError] = useState<string | null>(null);
  const [substratePillar, setSubstratePillar] = useState("");
  const [substrateCategory, setSubstrateCategory] = useState("");
  const [inspectingSubstrate, setInspectingSubstrate] = useState<string | null>(null);

  const [subRememberContent, setSubRememberContent] = useState("");
  const [subRememberPillar, setSubRememberPillar] = useState("experiential");
  const [subRememberCategory, setSubRememberCategory] = useState("knowledge");
  const [subRememberAbout, setSubRememberAbout] = useState("");
  const [subRememberConfidence, setSubRememberConfidence] = useState("0.75");

  const [subRecallQuery, setSubRecallQuery] = useState("");
  const [subRecallStrategy, setSubRecallStrategy] = useState("semantic");
  const [subRecallUncertain, setSubRecallUncertain] = useState(false);
  const [subRecallHits, setSubRecallHits] = useState<SubstrateRecallHit[]>([]);

  const [corroborateBy, setCorroborateBy] = useState("agent-b");

  const [bbSection, setBbSection] = useState("findings");
  const [bbKey, setBbKey] = useState("");
  const [bbValue, setBbValue] = useState("");
  const [bbEntries, setBbEntries] = useState<SubstrateBlackboardEntry[]>([]);

  const [dueIntentions, setDueIntentions] = useState<SubstrateRecord[]>([]);
  const [parametricEntries, setParametricEntries] = useState<ParametricRegistryItem[]>([]);
  // Per-card read failures. A failed read here used to collapse into []/null,
  // so an unreachable route rendered as an empty blackboard, "0 models", or
  // "0 due" — the opposite of what the route actually reported.
  type AuxErrors = {
    blackboard: string | null;
    due: string | null;
    parametric: string | null;
    watermark: string | null;
  };
  const [auxErrors, setAuxErrors] = useState<AuxErrors>({
    blackboard: null,
    due: null,
    parametric: null,
    watermark: null,
  });
  const [paramModelId, setParamModelId] = useState("");
  const [paramModelName, setParamModelName] = useState("");
  const [paramProvider, setParamProvider] = useState("");
  const [paramVersion, setParamVersion] = useState("");

  const [lifecycleWatermark, setLifecycleWatermark] = useState<LifecycleWatermark | null>(null);
  const [watermarkLoading, setWatermarkLoading] = useState(false);
  const [watermarkWorkspace, setWatermarkWorkspace] = useState("");

  const [sensoryFrameId, setSensoryFrameId] = useState("");
  const [sensoryContent, setSensoryContent] = useState("");
  const [sensoryModality, setSensoryModality] = useState("text");
  const [sensoryImportance, setSensoryImportance] = useState("0.8");
  const [sensorySalience, setSensorySalience] = useState("0.8");

  const [benchmarkReport, setBenchmarkReport] = useState<StrategyBenchmarkReport | null>(null);
  const [bundleJsonText, setBundleJsonText] = useState("");
  const [bundleImportReport, setBundleImportReport] = useState<SubstrateImportReport | null>(null);
  const [bundleDryRun, setBundleDryRun] = useState(true);

  const { flash } = useNoticeTimer(setNotice, 4500);

  const loadWorking = async () => {
    try {
      setWorkingItems(await fetchWorkingMemory());
      setWorkingError(null);
    } catch (e) {
      setWorkingError(errMsg(e));
    }
  };

  const loadBeliefs = async () => {
    try {
      const result = await fetchSemanticGraph();
      setSemanticNodes(result.nodes);
      setSemanticEdges(result.edges);
      setBeliefsError(null);
    } catch (e) {
      setBeliefsError(errMsg(e));
    }
    try {
      setSemanticConflictEvidence(await fetchSemanticConflictEvidence());
      setSemanticConflictError(null);
    } catch (e) {
      setSemanticConflictEvidence([]);
      setSemanticConflictError(errMsg(e));
    }
  };

  const loadSkills = async () => {
    try {
      setProceduralSkills(await fetchProceduralSkills());
      setSkillsError(null);
    } catch (e) {
      setSkillsError(errMsg(e));
    }
  };

  const loadSubstrate = async () => {
    try {
      setSubstrateRecords(
        await fetchSubstrateRecords({
          ...(substratePillar ? { pillar: substratePillar } : {}),
          ...(substrateCategory ? { category: substrateCategory } : {}),
          limit: 100,
        }),
      );
      setSubstrateError(null);
    } catch (e) {
      setSubstrateError(errMsg(e));
    }
  };

  const loadSubstrateAuxiliary = async () => {
    // Each card is settled independently: one unreachable route must not turn
    // the other cards' real answers into an empty view, and the empty value is
    // installed ONLY alongside the disclosed reason it is being shown.
    const settle = async <T,>(
      read: () => Promise<T>,
      key: keyof AuxErrors,
      onValue: (value: T) => void,
      empty: T,
    ) => {
      try {
        onValue(await read());
        setAuxErrors((prev) => ({ ...prev, [key]: null }));
      } catch (e) {
        onValue(empty);
        setAuxErrors((prev) => ({ ...prev, [key]: errMsg(e) }));
      }
    };
    await Promise.all([
      settle(() => fetchBlackboardSection(bbSection), "blackboard", setBbEntries, []),
      settle(() => fetchDueIntentions(), "due", setDueIntentions, []),
      settle(() => fetchParametricRegistry(), "parametric", setParametricEntries, []),
      settle(
        () => fetchLifecycleWatermark(watermarkWorkspace.trim() || undefined),
        "watermark",
        (res) => setLifecycleWatermark(res?.watermark ?? null),
        null,
      ),
    ]);
  };

  const loadWatermark = async () => {
    setWatermarkLoading(true);
    try {
      const res = await fetchLifecycleWatermark(watermarkWorkspace.trim() || undefined);
      setLifecycleWatermark(res?.watermark ?? null);
      setAuxErrors((prev) => ({ ...prev, watermark: null }));
    } catch (e) {
      // Kept on the watermark card: a failed watermark read is not a failure of
      // the substrate records list beside it.
      setAuxErrors((prev) => ({ ...prev, watermark: errMsg(e) }));
    } finally {
      setWatermarkLoading(false);
    }
  };

  const loadDueIntentionsList = async () => {
    try {
      setDueIntentions(await fetchDueIntentions());
      setAuxErrors((prev) => ({ ...prev, due: null }));
    } catch (e) {
      // This refresh belongs to the due-intentions card, not to the substrate
      // records card: writing it to `substrateError` blamed the wrong read.
      setAuxErrors((prev) => ({ ...prev, due: errMsg(e) }));
    }
  };

  const onPromoteSensory = async () => {
    if (!sensoryFrameId.trim() || !sensoryContent.trim()) return;
    setActionBusy(true);
    try {
      const imp = Number.parseFloat(sensoryImportance);
      const sal = Number.parseFloat(sensorySalience);
      const res = await promoteSensoryFrame({
        frame_id: sensoryFrameId.trim(),
        content: sensoryContent.trim(),
        importance: Number.isFinite(imp) ? imp : 0.8,
        salience: Number.isFinite(sal) ? sal : 0.8,
        modality: sensoryModality.trim() || "text",
      });
      flash(
        `Promoted sensory frame ${res.frame_id ?? sensoryFrameId.trim()} into record ${res.record_id ?? "ok"}.`,
      );
      setSensoryFrameId("");
      setSensoryContent("");
      await loadSubstrate();
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const inspectSubstrate = async (recordId: string) => {
    setInspectingSubstrate(recordId);
    try {
      setSubstrateDetail(await fetchSubstrateDetail(recordId));
      setSubstrateActionError(null);
    } catch (e) {
      setSubstrateDetail(null);
      setSubstrateActionError(errMsg(e));
    }
  };

  const onSubstrateRemember = async () => {
    if (!subRememberContent.trim()) return;
    setActionBusy(true);
    try {
      const conf = Number.parseFloat(subRememberConfidence);
      const result = await rememberSubstrateRecord({
        content: subRememberContent.trim(),
        pillar: subRememberPillar,
        category: subRememberCategory,
        ...(subRememberAbout.trim() ? { about: subRememberAbout.trim() } : {}),
        confidence: Number.isFinite(conf) ? conf : 0.75,
      });
      setSubRememberContent("");
      flash(`Substrate record ${result.mode}: ${result.record_id ?? "ok"}`);
      await loadSubstrate();
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onSubstrateRecall = async () => {
    if (!subRecallQuery.trim()) return;
    setActionBusy(true);
    try {
      const hits = await recallSubstrateRecords({
        query: subRecallQuery.trim(),
        ...(subRecallStrategy ? { strategy: subRecallStrategy } : {}),
        include_uncertain: subRecallUncertain,
        limit: 10,
      });
      setSubRecallHits(hits);
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onSubstrateForget = async (recordId: string) => {
    setActionBusy(true);
    try {
      await forgetSubstrateRecord(recordId);
      flash(`Soft-forgot record ${recordId}.`);
      await loadSubstrate();
      if (inspectingSubstrate === recordId) {
        await inspectSubstrate(recordId);
      }
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onSubstrateCorroborate = async (recordId: string) => {
    if (!corroborateBy.trim()) return;
    setActionBusy(true);
    try {
      const res = await corroborateSubstrateRecord(recordId, corroborateBy.trim(), 3);
      flash(
        res.promoted
          ? `Corroborated (${res.corroboration_count}) & promoted to authoritative!`
          : `Corroborated (${res.corroboration_count} distinct agents).`,
      );
      await inspectSubstrate(recordId);
      await loadSubstrate();
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onSubstrateOutcome = async (recordId: string, succeeded: boolean) => {
    setActionBusy(true);
    try {
      const res = await recordSubstrateOutcome(recordId, succeeded);
      flash(
        res.failure_lesson_id
          ? `Outcome recorded (conf ${res.confidence.toFixed(2)}); synthesized failure lesson ${res.failure_lesson_id}.`
          : `Procedural outcome recorded (new confidence ${res.confidence.toFixed(2)}).`,
      );
      await inspectSubstrate(recordId);
      await loadSubstrate();
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onPostBlackboard = async () => {
    if (!bbSection.trim() || !bbKey.trim() || !bbValue.trim()) return;
    setActionBusy(true);
    try {
      await postBlackboardEntry(bbSection.trim(), bbKey.trim(), { note: bbValue.trim() }, "ui");
      setBbValue("");
      flash(`Posted key "${bbKey.trim()}" to blackboard section "${bbSection.trim()}".`);
      setBbEntries(await fetchBlackboardSection(bbSection.trim()));
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onClearBlackboard = async () => {
    if (!bbSection.trim()) return;
    setActionBusy(true);
    try {
      const cleared = await clearBlackboardSection(bbSection.trim());
      flash(`Tombstone-cleared ${cleared} key(s) in section "${bbSection.trim()}".`);
      setBbEntries(await fetchBlackboardSection(bbSection.trim()));
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onUpsertParametric = async () => {
    if (!paramModelId.trim()) return;
    setActionBusy(true);
    try {
      await upsertParametricEntry({
        model_id: paramModelId.trim(),
        ...(paramModelName.trim() ? { model_name: paramModelName.trim() } : {}),
        ...(paramProvider.trim() ? { provider: paramProvider.trim() } : {}),
        ...(paramVersion.trim() ? { version: paramVersion.trim() } : {}),
      });
      setParamModelId("");
      setParamModelName("");
      flash("Registered parametric model entry.");
      setParametricEntries(await fetchParametricRegistry());
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  // The panel watches the canonical rows and their traces land: a bounded
  const onRecallFeedback = async (helpful: boolean) => {
    setActionBusy(true);
    try {
      await recordSubstrateRecallFeedback({
        strategy: subRecallStrategy,
        useful: helpful,
        hit_count: subRecallHits.length,
      });
      flash(
        `Recorded feedback (${helpful ? "+1 useful" : "0 unhelpful"}) for strategy ${subRecallStrategy}.`,
      );
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onTriggerLifecyclePass = async () => {
    setActionBusy(true);
    try {
      const res = await triggerSubstrateLifecyclePass(watermarkWorkspace.trim() || undefined);
      flash(
        `Lifecycle pass completed (watermark saved: ${res.report?.watermark_saved ? "yes" : "no"}).`,
      );
      await loadWatermark();
      await loadSubstrate();
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onExportBundle = async () => {
    setActionBusy(true);
    try {
      const bundle = await exportSubstrateBundle({ limit: 500 });
      setBundleJsonText(JSON.stringify(bundle, null, 2));
      flash(
        `Exported substrate bundle (${bundle.records.length} records, ${bundle.associations.length} associations).`,
      );
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onImportBundle = async () => {
    if (!bundleJsonText.trim()) return;
    setActionBusy(true);
    try {
      const parsed = JSON.parse(bundleJsonText) as SubstrateBundle;
      const report = await importSubstrateBundle(parsed, bundleDryRun);
      setBundleImportReport(report);
      flash(
        report.dry_run
          ? `Dry run: ${report.committed} would commit, ${report.skipped} would skip.`
          : `Imported: ${report.committed} records, ${report.relations_restored} relations.`,
      );
      if (!bundleDryRun) {
        await loadSubstrate();
      }
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onRunBenchmark = async () => {
    setActionBusy(true);
    try {
      const report = await runSubstrateBenchmark({ cleanup: true });
      setBenchmarkReport(report);
      flash(`Benchmark complete across ${report.strategies_evaluated} strategies.`);
    } catch (e) {
      setSubstrateActionError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };
  // 5-second refresh while the tab is open, stopped as soon as it closes.
  // The loaders are read through a ref so the poll starts on a tab change, not
  // on every render caused by the state it writes.
  const loadersRef = useRef({ loadSubstrate, loadSubstrateAuxiliary });
  useEffect(() => {
    loadersRef.current = { loadSubstrate, loadSubstrateAuxiliary };
  });
  useEffect(() => {
    if (tab !== "substrate") return;
    void loadersRef.current.loadSubstrate();
    void loadersRef.current.loadSubstrateAuxiliary();
    // Only the open tab needs the 5 s re-read; a hidden window cannot show
    // it, so the poll pauses and catches up on show.
    return followVisibility(
      () => window.setInterval(() => void loadersRef.current.loadSubstrate(), 5000),
      () => {
        void loadersRef.current.loadSubstrate();
      },
    );
  }, [tab]);

  const loadProspective = async () => {
    try {
      setProspectiveItems(await fetchProspectiveMemory());
      setProspectiveError(null);
    } catch (e) {
      setProspectiveError(errMsg(e));
    }
  };

  const loadAll = async () => {
    setLoading(true);
    setError(null);
    setFactsError(null);
    setOverviewError(null);
    setStatus(null);
    setStatusError(null);
    try {
      const [mem, st, cog] = await Promise.all([
        fetchMemory()
          .then((value) => ({ ok: true as const, value }))
          .catch((e) => ({ ok: false as const, error: errMsg(e) })),
        fetchMemoryStatus()
          .then((value) => ({ ok: true as const, value }))
          .catch((e) => ({ ok: false as const, error: errMsg(e) })),
        fetchCognitiveOverview()
          .then((value) => ({ ok: true as const, value }))
          .catch((e) => ({ ok: false as const, error: errMsg(e) })),
      ]);
      if (mem.ok) {
        setFacts(mem.value.facts);
      } else {
        setFactsError(mem.error);
      }
      if (st.ok) {
        setStatus(st.value);
        setStatusError(null);
      } else {
        setStatus(null);
        setStatusError(st.error);
      }
      if (cog.ok) {
        setCognitive(cog.value);
      } else {
        setCognitive(null);
        setOverviewError(cog.error);
      }

      void loadWorking();
      void loadBeliefs();
      void loadSkills();
      void loadProspective();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  };

  const loadAllRef = useRef(loadAll);
  useEffect(() => {
    loadAllRef.current = loadAll;
  });
  useEffect(() => {
    void loadAllRef.current();
  }, []);

  const onRunRecall = async () => {
    if (!recallQuery.trim()) return;
    setSearching(true);
    setRecallError(null);
    try {
      setRecallResult(
        await recallCognitiveMemory({
          query: recallQuery.trim(),
          limit: recallLimit,
        }),
      );
    } catch (e) {
      setRecallResult(null);
      setRecallError(errMsg(e));
    } finally {
      setSearching(false);
    }
  };

  const onTransitionProspective = async (
    item: ProspectiveMemoryItem,
    action: "complete" | "cancel",
  ) => {
    setActionBusy(true);
    try {
      await transitionProspectiveMemory(item.id, action);
      flash(action === "complete" ? "Reminder marked complete." : "Reminder cancelled.");
      await Promise.all([
        loadProspective(),
        fetchMemoryStatus()
          .then((nextStatus) => {
            setStatus(nextStatus);
            setStatusError(null);
          })
          .catch((e) => setStatusError(errMsg(e))),
      ]);
    } catch (e) {
      setProspectiveError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onTriggerConsolidation = async () => {
    setActionBusy(true);
    try {
      const result = await triggerConsolidation();
      setConsolidationResult(result);
      flash(
        `Consolidation moved ${countText(result.moved)} episodic ${result.moved === 1 ? "memory" : "memories"} into semantic facts.`,
      );
      await loadAll();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onTriggerReconciliation = async () => {
    setActionBusy(true);
    try {
      const result = await triggerBeliefReconciliation();
      setReconciliationResult(result);
      flash(
        `Reconciliation cleared ${countText(result.cleared_working)} working ${result.cleared_working === 1 ? "item" : "items"} and cancelled ${countText(result.cancelled_intentions)} pending ${result.cancelled_intentions === 1 ? "reminder" : "reminders"}.`,
      );
      await loadAll();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setActionBusy(false);
    }
  };

  const onAddWorking = async () => {
    if (!draftWmTask.trim() || !draftWmValue.trim()) return;
    try {
      await addWorkingMemory(draftWmTask.trim(), draftWmKey, draftWmValue.trim());
      setDraftWmValue("");
      flash("Working memory scratchpad updated.");
      await loadWorking();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const onClearWorking = () => {
    setPendingConfirm({
      title: "Clear working memory?",
      description: "Every item in the working scratchpad is removed.",
      confirmLabel: "Clear",
      destructive: true,
      run: async () => {
        try {
          await clearWorkingMemory();
          setWorkingItems([]);
          flash("Working memory cleared.");
        } catch (e) {
          setError(errMsg(e));
        }
      },
    });
  };

  const onAddBelief = async () => {
    if (!draftSub.trim() || !draftPred.trim() || !draftObj.trim()) return;
    try {
      await addSemanticBelief(draftSub.trim(), draftPred.trim(), draftObj.trim());
      setDraftSub("");
      setDraftPred("");
      setDraftObj("");
      flash("Semantic belief saved.");
      await loadBeliefs();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const onRegisterSkill = async () => {
    if (!draftSkillId.trim() || !draftSkillTitle.trim()) return;
    try {
      const steps = draftSkillSteps
        .split("\n")
        .map((step) => step.trim())
        .filter(Boolean);
      await registerProceduralSkill(draftSkillId.trim(), draftSkillTitle.trim(), steps);
      setDraftSkillId("");
      setDraftSkillTitle("");
      setDraftSkillSteps("");
      flash("Procedural skill saved.");
      await loadSkills();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const onDeleteBelief = (nodeId: string) => {
    setPendingConfirm({
      title: "Delete this semantic belief?",
      confirmLabel: "Delete",
      destructive: true,
      run: async () => {
        try {
          await deleteSemanticBelief(nodeId);
          setSemanticNodes((prev) => prev.filter((node) => node.id !== nodeId));
          setSemanticEdges((prev) => prev.filter((edge) => edge.id !== nodeId));
          flash("Semantic belief removed.");
        } catch (e) {
          setError(errMsg(e));
        }
      },
    });
  };

  const onDeleteSkill = (skillId: string) => {
    setPendingConfirm({
      title: "Delete this procedural skill?",
      confirmLabel: "Delete",
      destructive: true,
      run: async () => {
        try {
          await deleteProceduralSkill(skillId);
          setProceduralSkills((prev) => prev.filter((skill) => skill.skill_id !== skillId));
          flash("Procedural skill removed.");
        } catch (e) {
          setError(errMsg(e));
        }
      },
    });
  };

  const onAddFact = async () => {
    if (!draftFact.trim()) return;
    try {
      await addFact(draftFact.trim());
      setDraftFact("");
      flash("Fact saved to memory.");
      await loadAll();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const onDeleteFact = (id: string) => {
    setPendingConfirm({
      title: "Forget this fact?",
      confirmLabel: "Forget",
      destructive: true,
      run: async () => {
        try {
          await deleteFact(id);
          await loadAll();
        } catch (e) {
          setError(errMsg(e));
        }
      },
    });
  };

  // The tab's own handler: selecting a memory domain also refreshes the reads
  // that domain owns, exactly as the old tab buttons did.
  const onSelectTab = (id: string) => {
    const next = TAB_IDS.find((candidate) => candidate === id);
    if (!next) return;
    setTab(next);
    if (next === "beliefs") void loadBeliefs();
    else if (next === "skills") void loadSkills();
    else if (next === "working") void loadWorking();
    else if (next === "prospective") void loadProspective();
  };

  const onSelectSubstrateTab = (id: string) => {
    const next = SUBSTRATE_TAB_IDS.find((candidate) => candidate === id);
    if (next) setSubstrateTab(next);
  };

  // A count is only shown when its read succeeded: "?" is not a number and an
  // unreachable route must not render as a measured zero.
  const tabItems = [
    { id: "overview", label: TAB_LABELS.overview },
    { id: "recall", label: TAB_LABELS.recall },
    { id: "beliefs", label: TAB_LABELS.beliefs, count: beliefsError ? null : semanticNodes.length },
    { id: "skills", label: TAB_LABELS.skills, count: skillsError ? null : proceduralSkills.length },
    { id: "working", label: TAB_LABELS.working, count: workingError ? null : workingItems.length },
    { id: "facts", label: TAB_LABELS.facts, count: factsError ? null : facts.length },
    {
      id: "substrate",
      label: TAB_LABELS.substrate,
      count: substrateError ? null : substrateRecords.length,
    },
    {
      id: "prospective",
      label: TAB_LABELS.prospective,
      count: prospectiveError ? null : prospectiveItems.length,
    },
  ];

  const substrateTabItems = [
    {
      id: "records",
      label: SUBSTRATE_TAB_LABELS.records,
      count: substrateError ? null : substrateRecords.length,
    },
    { id: "write", label: SUBSTRATE_TAB_LABELS.write },
    { id: "coordination", label: SUBSTRATE_TAB_LABELS.coordination },
    { id: "maintenance", label: SUBSTRATE_TAB_LABELS.maintenance },
  ];

  // The inspected record is nullable on the wire; keep it nullable here too so
  // the action row can only render with a real id instead of asserting one.
  const detailRecord = substrateDetail?.record ?? null;

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Memory"
          description="Measured memory from the Phoenix runtime: flat facts, working scratchpad, semantic beliefs, procedural skills, and reminders."
          badge={
            <span className="flex flex-wrap items-center gap-1.5">
              {overviewError && <Badge tone="red">overview unavailable</Badge>}
              {status && (
                <Badge
                  tone={status.retrieval_enabled === true ? "green" : "gray"}
                  title="GET /api/memory/status → retrieval_enabled. A missing value is shown as not reported."
                >
                  retrieval {boolText(status.retrieval_enabled)}
                </Badge>
              )}
              {cognitive && (
                <Badge
                  tone="blue"
                  title="GET /api/memory/cognitive/overview → per-tier counts. A breakdown, not a total, and not comparable to the record count."
                >
                  {cognitive.tiers.length} tier{cognitive.tiers.length === 1 ? "" : "s"} in overview
                </Badge>
              )}
              {status && (
                <Badge
                  tone="gray"
                  title="GET /api/memory/status → local_items: records the store counted. Not the tier breakdown's total."
                >
                  records {countText(status.local_items)}
                </Badge>
              )}
              {!status && !statusError && <Badge tone="gray">memory status: checking…</Badge>}
            </span>
          }
          actions={
            <>
              <Btn
                variant="ghost"
                onClick={() =>
                  void reloadMemory()
                    .then(loadAll)
                    .catch((e) => setError(errMsg(e)))
                }
              >
                <RefreshCw className="size-3.5" /> Reload
              </Btn>
              <Btn
                variant="ghost"
                onClick={() => void onTriggerConsolidation()}
                disabled={actionBusy}
                ariaLabel="Run consolidation: move eligible episodic memories into semantic facts"
              >
                <Moon className="size-3.5 text-agent-accent-2" /> Run consolidation
              </Btn>
              <Btn
                variant="ghost"
                onClick={() => void onTriggerReconciliation()}
                disabled={actionBusy}
                ariaLabel="Reconcile: clear expired working memory and due reminders"
              >
                <Sparkles className="size-3.5 text-agent-status-attention" /> Reconcile
              </Btn>
            </>
          }
          tabs={
            <PageTabs
              aria-label="Memory domains"
              items={tabItems}
              value={tab}
              onChange={onSelectTab}
            />
          }
        />

        {error && <ErrorBox message={error} onRetry={() => void loadAll()} />}
        {notice && <Notice message={notice} />}
        {statusError && (
          <output className="block rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-1.5 text-xs text-destructive">
            Memory status is unavailable: {statusError}. Retrieval settings and tier counts stay
            unknown until the status read succeeds.
          </output>
        )}

        {loading ? (
          <SkeletonList rows={4} />
        ) : (
          <>
            {tab === "overview" && (
              <SectionTabPanel label={TAB_LABELS.overview} active={true} className="space-y-4">
                <MemoryRuntimeCard status={status} error={statusError} />

                <SettingsCard
                  title="Cognitive tiers"
                  description="Row counts per memory tier from GET /api/memory/cognitive/overview. A per-tier breakdown, not the active-record count on the runtime card, and never summed with it. A tier absent here was not consulted by the plugin (disabled or unsupported), not measured as zero, and legacy rows may be capped."
                >
                  <div className="py-3">
                    <StateBoundary
                      error={
                        overviewError
                          ? `Cognitive overview unavailable — tier counts could not be loaded, so none are shown. (${overviewError})`
                          : null
                      }
                      empty={cognitive !== null && cognitive.tiers.length === 0}
                      emptyState={
                        <EmptyState
                          title="No tier counts reported"
                          hint="The runtime answered the overview route with an empty tier list. That is a measured empty response, not a failed read."
                        />
                      }
                      onRetry={() => void loadAll()}
                    >
                      {cognitive ? (
                        <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 gap-3">
                          {cognitive.tiers.map((tier) => (
                            <StatCard
                              key={tier.tier}
                              label={tierLabel(tier.tier)}
                              value={countText(tier.count)}
                              sub={
                                tier.count === null ? "count not reported" : `tier: ${tier.tier}`
                              }
                            />
                          ))}
                        </div>
                      ) : null}
                    </StateBoundary>
                  </div>
                </SettingsCard>

                <div className="grid gap-3 xl:grid-cols-2">
                  <ConsolidationCard result={consolidationResult} />
                  <ReconciliationCard
                    result={reconciliationResult}
                    evidence={semanticConflictEvidence}
                    evidenceError={semanticConflictError}
                  />
                </div>
              </SectionTabPanel>
            )}

            {tab === "prospective" && (
              <SectionTabPanel label={TAB_LABELS.prospective} active={true} className="space-y-4">
                <SettingsCard
                  title="Reminders & Commitments"
                  description="Rows returned by GET /api/memory/prospective. The server's state word is shown verbatim."
                >
                  <fieldset
                    className="m-0 min-w-0 border-0 p-0 space-y-3 py-3"
                    aria-label="Manage reminders and commitments"
                  >
                    <div className="flex items-center justify-between gap-3">
                      <span className="text-xs font-semibold">Stored reminders</span>
                      <Btn
                        variant="ghost"
                        onClick={() => void loadProspective()}
                        disabled={actionBusy}
                      >
                        <RefreshCw className="size-3.5" /> Refresh
                      </Btn>
                    </div>
                    <StateBoundary
                      error={
                        prospectiveError
                          ? `Reminder data unavailable — this is not an empty list. (${prospectiveError})`
                          : null
                      }
                      empty={prospectiveItems.length === 0}
                      emptyState={
                        <EmptyState
                          title="No reminders stored"
                          hint="The runtime returned an empty prospective-memory list. This is a measured empty response."
                        />
                      }
                      onRetry={() => void loadProspective()}
                    >
                      <div className="space-y-2">
                        {prospectiveItems.map((item) => {
                          const due = item.due_at ? timeText(item.due_at) : null;
                          const active = item.state === "pending";
                          return (
                            <article
                              key={item.id || item.intent}
                              className="cv-auto-row rounded-xl border border-border/60 bg-card p-3 space-y-2"
                            >
                              <div className="flex flex-wrap items-start justify-between gap-3">
                                <div className="min-w-0 space-y-1">
                                  <p className="text-sm whitespace-pre-wrap break-words">
                                    {item.intent || "Intent not reported"}
                                  </p>
                                  <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                                    <Badge tone={prospectiveTone(item.state)}>{item.state}</Badge>
                                    {due && <span>Due {due}</span>}
                                    <span>Created {timeText(item.created_at)}</span>
                                    {item.completed_at && (
                                      <span>Completed {timeText(item.completed_at)}</span>
                                    )}
                                  </div>
                                </div>
                                {active && (
                                  <div className="flex shrink-0 gap-2">
                                    <Btn
                                      onClick={() => void onTransitionProspective(item, "complete")}
                                      disabled={actionBusy}
                                    >
                                      <CheckCircle2 className="size-3.5" /> Complete
                                    </Btn>
                                    <Btn
                                      variant="ghost"
                                      onClick={() => void onTransitionProspective(item, "cancel")}
                                      disabled={actionBusy}
                                    >
                                      <Trash2 className="size-3.5" /> Cancel
                                    </Btn>
                                  </div>
                                )}
                              </div>
                            </article>
                          );
                        })}
                      </div>
                    </StateBoundary>
                  </fieldset>
                </SettingsCard>
              </SectionTabPanel>
            )}

            {tab === "recall" && (
              <SectionTabPanel label={TAB_LABELS.recall} active={true} className="space-y-4">
                <SettingsCard
                  title="Search memory"
                  description="The runtime searches episodic, semantic, procedural, working, and prospective rows by text."
                >
                  <div className="py-3">
                    <Field
                      label="Recall query"
                      hint="Enter a query, choose how many hits to return, then run it."
                    >
                      <div className="flex flex-col gap-2 sm:flex-row">
                        <input
                          value={recallQuery}
                          onChange={(e) => setRecallQuery(e.target.value)}
                          onKeyDown={(e) => e.key === "Enter" && void onRunRecall()}
                          placeholder="Enter query to search memory…"
                          className={inputCls}
                        />
                        <label className="flex items-center gap-2 text-xs text-muted-foreground">
                          Limit
                          <input
                            type="number"
                            min={1}
                            max={200}
                            value={recallLimit}
                            onChange={(e) => setRecallLimit(Number(e.target.value))}
                            className="w-20 bg-card border border-border/70 rounded-xl px-2 py-2 text-xs"
                          />
                        </label>
                        <Btn
                          onClick={() => void onRunRecall()}
                          disabled={searching || !recallQuery.trim()}
                        >
                          <Search className="size-3.5" /> Recall
                        </Btn>
                      </div>
                    </Field>
                  </div>
                </SettingsCard>

                <SettingsCard
                  title="Recall hits"
                  description="What the runtime matched for the last query, across every memory tier."
                >
                  <div className="space-y-2 py-3">
                    <div className="text-xs font-semibold text-muted-foreground">
                      Recall hits ({recallResult?.hits.length ?? 0})
                      {recallResult?.count !== null && recallResult?.count !== undefined
                        ? ` · server count ${countText(recallResult.count)}`
                        : ""}
                    </div>
                    <StateBoundary
                      loading={searching}
                      skeleton={<SkeletonList rows={3} />}
                      error={recallError}
                      empty={recallResult === null || recallResult.hits.length === 0}
                      emptyState={
                        recallResult === null ? (
                          <EmptyState
                            title="No recall run yet"
                            hint="Enter a query and press Recall."
                          />
                        ) : (
                          <EmptyState
                            title="No matches found"
                            hint="The runtime returned zero hits for this query."
                          />
                        )
                      }
                      onRetry={() => void onRunRecall()}
                    >
                      <div className="space-y-2">
                        {recallResult?.hits.map((item) => {
                          const title = item.title ?? (item.content || item.id || "Untitled hit");
                          const detail =
                            item.content && item.content !== title ? item.content : null;
                          return (
                            <div
                              key={`${item.tier}-${item.id ?? title}`}
                              className="cv-auto-row rounded-xl border border-border/60 bg-card p-3 space-y-2"
                            >
                              <div className="flex items-start justify-between gap-2">
                                <div className="flex items-center gap-2 flex-wrap">
                                  <span className="text-xs font-semibold text-foreground">
                                    {title}
                                  </span>
                                  <Badge tone="blue">{item.tier}</Badge>
                                  {item.state && (
                                    <Badge tone={semanticTone(item.state)}>{item.state}</Badge>
                                  )}
                                </div>
                                <div className="flex items-center gap-2 text-xs font-mono text-muted-foreground">
                                  {item.confidence !== null && (
                                    <span>Confidence {Math.round(item.confidence * 100)}%</span>
                                  )}
                                  {item.strength !== null && (
                                    <span>Strength {Math.round(item.strength * 100)}%</span>
                                  )}
                                </div>
                              </div>
                              {detail && (
                                <p className="text-xs text-muted-foreground leading-relaxed whitespace-pre-wrap">
                                  {detail}
                                </p>
                              )}
                            </div>
                          );
                        })}
                      </div>
                    </StateBoundary>
                  </div>
                </SettingsCard>
              </SectionTabPanel>
            )}

            {tab === "beliefs" && (
              <SectionTabPanel label={TAB_LABELS.beliefs} active={true} className="space-y-4">
                <SettingsCard
                  title="Add semantic belief"
                  description="Writes one subject–predicate–object belief into the semantic graph."
                >
                  <div className="space-y-3 py-3">
                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                      <input
                        value={draftSub}
                        onChange={(e) => setDraftSub(e.target.value)}
                        placeholder="Subject (e.g. UserPreferredLanguage)"
                        className={inputCls}
                      />
                      <input
                        value={draftPred}
                        onChange={(e) => setDraftPred(e.target.value)}
                        placeholder="Predicate (e.g. is_configured_as)"
                        className={inputCls}
                      />
                      <input
                        value={draftObj}
                        onChange={(e) => setDraftObj(e.target.value)}
                        placeholder="Object (e.g. TypeScript)"
                        className={inputCls}
                      />
                    </div>
                    <div className="flex justify-end">
                      <Btn
                        onClick={() => void onAddBelief()}
                        disabled={!draftSub.trim() || !draftPred.trim() || !draftObj.trim()}
                      >
                        <Plus className="size-3.5" /> Save belief
                      </Btn>
                    </div>
                  </div>
                </SettingsCard>

                <SettingsCard
                  title="Stored beliefs"
                  description="Semantic graph nodes the runtime currently holds."
                >
                  <div className="py-3">
                    <StateBoundary
                      error={
                        beliefsError
                          ? `Semantic beliefs unavailable — failed to load, not empty. (${beliefsError})`
                          : null
                      }
                      empty={semanticNodes.length === 0}
                      emptyState={
                        <EmptyState
                          title="No semantic beliefs"
                          hint="Add a belief above or consolidate episodic memory."
                        />
                      }
                      onRetry={() => void loadBeliefs()}
                    >
                      <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
                        {semanticNodes.map((node) => (
                          <div
                            key={node.id || `${node.subject}-${node.predicate}-${node.object}`}
                            className="cv-auto-row rounded-xl border border-border/60 bg-card p-3 space-y-1.5"
                          >
                            <div className="flex items-center justify-between">
                              <span className="text-xs font-semibold text-foreground">
                                {node.subject || "Subject not reported"}
                              </span>
                              <div className="flex items-center gap-1.5">
                                <Badge tone={semanticTone(node.state)}>{node.state}</Badge>
                                <button
                                  type="button"
                                  onClick={() => onDeleteBelief(node.id)}
                                  className="text-muted-foreground/60 hover:text-agent-status-error transition-colors p-0.5 rounded"
                                  aria-label="Delete belief"
                                >
                                  <Trash2 className="size-3" />
                                </button>
                              </div>
                            </div>
                            <p className="text-xs text-muted-foreground font-mono">
                              <span className="text-primary">
                                {node.predicate ?? "predicate not reported"}
                              </span>
                              {" → "}
                              {node.object ?? "object not reported"}
                            </p>
                            {node.superseded_by ? (
                              <p className="text-xs text-muted-foreground">
                                Superseded by belief {node.superseded_by}
                              </p>
                            ) : null}
                            {node.content && (
                              <p className="text-xs text-muted-foreground whitespace-pre-wrap">
                                {node.content}
                              </p>
                            )}
                            <div className="flex items-center justify-between text-xs text-muted-foreground pt-1">
                              <span>
                                Confidence:{" "}
                                {node.confidence === null
                                  ? "not reported"
                                  : `${Math.round(node.confidence * 100)}%`}
                              </span>
                              <span>Updated: {timeText(node.updated_at)}</span>
                            </div>
                          </div>
                        ))}
                      </div>
                    </StateBoundary>
                  </div>
                </SettingsCard>

                {!beliefsError && semanticNodes.length > 0 && (
                  <SettingsCard
                    title="Relationships"
                    description="Complete subject–predicate–object edges between stored beliefs."
                  >
                    <div className="space-y-2 py-3">
                      <div className="flex items-center justify-between">
                        <span className="text-xs font-semibold text-foreground">Edges</span>
                        <Badge tone="gray">{semanticEdges.length}</Badge>
                      </div>
                      {semanticEdges.length === 0 ? (
                        <p className="text-xs text-muted-foreground">
                          No complete subject–predicate–object relationships are available.
                        </p>
                      ) : (
                        <ul className="space-y-1.5">
                          {semanticEdges.map((edge) => {
                            return (
                              <li
                                key={edge.id}
                                className="cv-auto-row flex flex-wrap items-center gap-1.5 text-xs"
                              >
                                <span className="text-foreground">{edge.from_id}</span>
                                <span className="text-primary font-mono">{edge.relation}</span>
                                <span className="text-foreground">{edge.to_id}</span>
                                {edge.weight !== null && (
                                  <span className="text-xs text-muted-foreground">
                                    weight {edge.weight}
                                  </span>
                                )}
                                {edge.valid_to && (
                                  <span className="text-xs text-muted-foreground">
                                    valid until {timeText(edge.valid_to)}
                                  </span>
                                )}
                              </li>
                            );
                          })}
                        </ul>
                      )}
                    </div>
                  </SettingsCard>
                )}
              </SectionTabPanel>
            )}

            {tab === "skills" && (
              <SectionTabPanel label={TAB_LABELS.skills} active={true} className="space-y-4">
                <SettingsCard
                  title="Register procedural skill"
                  description="Saves a reusable procedure with its ordered execution steps."
                >
                  <div className="space-y-3 py-3">
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                      <input
                        value={draftSkillId}
                        onChange={(e) => setDraftSkillId(e.target.value)}
                        placeholder="Skill id (e.g. run_lint_and_build)"
                        className={inputCls}
                      />
                      <input
                        value={draftSkillTitle}
                        onChange={(e) => setDraftSkillTitle(e.target.value)}
                        placeholder="Title (e.g. Run lint and build)"
                        className={inputCls}
                      />
                    </div>
                    <textarea
                      value={draftSkillSteps}
                      onChange={(e) => setDraftSkillSteps(e.target.value)}
                      placeholder="Execution steps (one per line)"
                      rows={3}
                      className={inputCls}
                    />
                    <div className="flex justify-end">
                      <Btn
                        onClick={() => void onRegisterSkill()}
                        disabled={!draftSkillId.trim() || !draftSkillTitle.trim()}
                      >
                        <Plus className="size-3.5" /> Save skill
                      </Btn>
                    </div>
                  </div>
                </SettingsCard>

                <SettingsCard
                  title="Stored procedural skills"
                  description="Skills the runtime can follow, with their recorded success rate."
                >
                  <div className="py-3">
                    <StateBoundary
                      error={
                        skillsError
                          ? `Procedural skills unavailable — failed to load, not empty. (${skillsError})`
                          : null
                      }
                      empty={proceduralSkills.length === 0}
                      emptyState={
                        <EmptyState
                          title="No procedural skills"
                          hint="Register a skill above. The runtime returns an empty list when none are stored."
                        />
                      }
                      onRetry={() => void loadSkills()}
                    >
                      <div className="space-y-2">
                        {proceduralSkills.map((skill) => {
                          const total =
                            skill.success_count !== null && skill.failure_count !== null
                              ? skill.success_count + skill.failure_count
                              : null;
                          const rate =
                            total !== null && total > 0 && skill.success_count !== null
                              ? skill.success_count / total
                              : null;
                          return (
                            <div
                              key={skill.id || skill.skill_id}
                              className="cv-auto-row rounded-xl border border-border/60 bg-card p-3 space-y-2"
                            >
                              <div className="flex items-center justify-between">
                                <div>
                                  <span className="text-xs font-bold text-foreground">
                                    {skill.title || "Title not reported"}
                                  </span>
                                  <span className="ml-2 font-mono text-xs text-muted-foreground">
                                    {skill.skill_id}
                                  </span>
                                </div>
                                <div className="flex items-center gap-1.5">
                                  <Badge
                                    tone={rate === null ? "gray" : rate >= 0.8 ? "green" : "amber"}
                                  >
                                    {rate === null
                                      ? "no outcomes recorded"
                                      : `${Math.round(rate * 100)}% success`}
                                  </Badge>
                                  <button
                                    type="button"
                                    onClick={() => onDeleteSkill(skill.skill_id)}
                                    className="text-muted-foreground/60 hover:text-agent-status-error transition-colors p-0.5 rounded"
                                    aria-label="Delete skill"
                                  >
                                    <Trash2 className="size-3" />
                                  </button>
                                </div>
                              </div>
                              <div className="flex gap-2 text-xs text-muted-foreground">
                                <span>{countText(skill.success_count)} success</span>
                                <span>·</span>
                                <span>{countText(skill.failure_count)} failure</span>
                              </div>
                              {skill.steps.length > 0 && (
                                <ol className="list-decimal list-inside text-xs text-muted-foreground space-y-0.5">
                                  {skill.steps.map((step) => (
                                    <li key={step}>{step}</li>
                                  ))}
                                </ol>
                              )}
                            </div>
                          );
                        })}
                      </div>
                    </StateBoundary>
                  </div>
                </SettingsCard>
              </SectionTabPanel>
            )}

            {tab === "working" && (
              <SectionTabPanel label={TAB_LABELS.working} active={true} className="space-y-4">
                <SettingsCard
                  title="Working memory"
                  description="Short-lived scratchpad rows for the running task."
                >
                  <div className="space-y-3 py-3">
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-semibold">Add to working memory</span>
                      <Btn
                        variant="danger"
                        onClick={onClearWorking}
                        disabled={workingItems.length === 0}
                      >
                        <Trash2 className="size-3.5" /> Clear scratchpad
                      </Btn>
                    </div>
                    <div className="grid grid-cols-1 sm:grid-cols-[1fr_10rem_2fr_auto] gap-2">
                      <input
                        value={draftWmTask}
                        onChange={(e) => setDraftWmTask(e.target.value)}
                        placeholder="Task id"
                        className={inputCls}
                      />
                      <select
                        value={draftWmKey}
                        onChange={(e) => setDraftWmKey(e.target.value)}
                        className="bg-card border border-border/70 rounded-xl px-2.5 py-2 text-xs"
                      >
                        <option value="goal">goal</option>
                        <option value="hypothesis">hypothesis</option>
                        <option value="focus">focus</option>
                        <option value="scratch">scratch</option>
                      </select>
                      <input
                        value={draftWmValue}
                        onChange={(e) => setDraftWmValue(e.target.value)}
                        onKeyDown={(e) => e.key === "Enter" && void onAddWorking()}
                        placeholder="Value"
                        className={inputCls}
                      />
                      <Btn
                        onClick={() => void onAddWorking()}
                        disabled={!draftWmTask.trim() || !draftWmValue.trim()}
                      >
                        <Plus className="size-3.5" /> Add
                      </Btn>
                    </div>
                  </div>
                </SettingsCard>

                <SettingsCard
                  title="Stored working memory"
                  description="Rows the runtime returned for this scratchpad."
                >
                  <div className="py-3">
                    <StateBoundary
                      error={
                        workingError
                          ? `Working memory unavailable — failed to load, not empty. (${workingError})`
                          : null
                      }
                      empty={workingItems.length === 0}
                      emptyState={
                        <EmptyState
                          title="Working memory empty"
                          hint="The runtime returned no working-memory rows."
                        />
                      }
                      onRetry={() => void loadWorking()}
                    >
                      <div className="space-y-2">
                        {workingItems.map((item) => (
                          <div
                            key={item.id}
                            className="cv-auto-row rounded-xl border border-border/60 bg-card p-3 space-y-1"
                          >
                            <div className="flex flex-wrap items-center gap-2">
                              <Badge tone="purple">{item.key || "key not reported"}</Badge>
                              <span className="text-xs text-foreground font-medium whitespace-pre-wrap break-words">
                                {item.value || "Value not reported"}
                              </span>
                            </div>
                            <div className="flex flex-wrap gap-3 text-xs text-muted-foreground">
                              <span>Task: {item.task_id || "not reported"}</span>
                              <span>Created: {timeText(item.created_at)}</span>
                              {item.expires_at && <span>Expires: {timeText(item.expires_at)}</span>}
                            </div>
                          </div>
                        ))}
                      </div>
                    </StateBoundary>
                  </div>
                </SettingsCard>
              </SectionTabPanel>
            )}

            {tab === "substrate" && (
              <SectionTabPanel label={TAB_LABELS.substrate} active={true} className="space-y-4">
                <PageTabs
                  aria-label="Substrate views"
                  variant="segmented"
                  items={substrateTabItems}
                  value={substrateTab}
                  onChange={onSelectSubstrateTab}
                />

                {substrateError && substrateTab !== "records" && (
                  <ErrorBox
                    message={`The substrate records list could not be read: ${substrateError}`}
                    onRetry={() => void loadSubstrate()}
                  />
                )}
                {substrateActionError && (
                  <ErrorBox
                    message={`Substrate action failed: ${substrateActionError}`}
                    onDismiss={() => setSubstrateActionError(null)}
                  />
                )}

                {substrateTab === "records" && (
                  <SectionTabPanel
                    label={SUBSTRATE_TAB_LABELS.records}
                    active={true}
                    className="space-y-4"
                  >
                    <SettingsCard
                      title="Canonical memory substrate"
                      description="One memory_item table · pillar / category · tri-temporal rows · auto-refresh every 5s"
                    >
                      <div className="space-y-3 py-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <span className="text-xs font-semibold">Records</span>
                          <Badge tone="blue">{substrateRecords.length} records</Badge>
                        </div>
                        <div className="flex flex-wrap gap-2">
                          <select
                            value={substratePillar}
                            onChange={(e) => setSubstratePillar(e.target.value)}
                            className={inputCls}
                            aria-label="Filter by trust pillar"
                          >
                            <option value="">All pillars</option>
                            {[
                              "authoritative",
                              "experiential",
                              "elaboration",
                              "reflection",
                              "consolidation",
                            ].map((pillar) => (
                              <option key={pillar} value={pillar}>
                                {pillar}
                              </option>
                            ))}
                          </select>
                          <select
                            value={substrateCategory}
                            onChange={(e) => setSubstrateCategory(e.target.value)}
                            className={inputCls}
                            aria-label="Filter by memory category"
                          >
                            <option value="">All categories</option>
                            {[
                              "episodic",
                              "identity",
                              "knowledge",
                              "context",
                              "instructions",
                              "uncertainty",
                              "procedural",
                              "case",
                              "summary",
                            ].map((category) => (
                              <option key={category} value={category}>
                                {category}
                              </option>
                            ))}
                          </select>
                          <Btn onClick={() => void loadSubstrate()}>Refresh</Btn>
                        </div>
                        <StateBoundary
                          error={
                            substrateError
                              ? `The substrate records list could not be read — failed to load, not empty. (${substrateError})`
                              : null
                          }
                          empty={substrateRecords.length === 0}
                          emptyState={
                            <EmptyState
                              title="No canonical records"
                              hint="Remember something through the memory tools and it will appear here."
                            />
                          }
                          onRetry={() => void loadSubstrate()}
                        >
                          <div className="space-y-2">
                            {substrateRecords.map((record) => (
                              <button
                                type="button"
                                key={record.id}
                                onClick={() => void inspectSubstrate(record.id)}
                                className={`cv-auto-row w-full rounded-xl border px-4 py-2.5 text-left transition-colors ${
                                  inspectingSubstrate === record.id
                                    ? "border-primary bg-primary/5"
                                    : "border-border/60 bg-card hover:bg-muted"
                                }`}
                              >
                                <div className="flex items-center gap-2 flex-wrap">
                                  <Badge tone="blue">{record.pillar}</Badge>
                                  <Badge tone="gray">{record.category}</Badge>
                                  <Badge tone={record.state === "active" ? "green" : "gray"}>
                                    {record.state}
                                  </Badge>
                                  {record.about && (
                                    <span className="text-xs text-muted-foreground">
                                      about: {record.about}
                                    </span>
                                  )}
                                </div>
                                <p className="mt-1.5 text-xs line-clamp-2">
                                  {record.content || "Content not reported"}
                                </p>
                                <p className="mt-1 text-xs text-muted-foreground">
                                  {record.source_kind
                                    ? `source: ${record.source_kind}`
                                    : "source: unstamped"}
                                  {record.source_ref ? ` · ${record.source_ref}` : ""}
                                  {record.created_at ? ` · ${timeText(record.created_at)}` : ""}
                                </p>
                              </button>
                            ))}
                          </div>
                        </StateBoundary>
                      </div>
                    </SettingsCard>

                    {substrateDetail && (
                      <SettingsCard
                        title="Provenance, trace & governance layer"
                        description={`${substrateDetail.recent_traces.length} recent recall traces · ${substrateDetail.associations.length} linked_to edges · ${substrateDetail.corroboration_count ?? 0} corroboration(s)`}
                      >
                        <div className="space-y-2 py-3">
                          {detailRecord && (
                            <div className="flex flex-wrap items-center gap-1.5">
                              <input
                                value={corroborateBy}
                                onChange={(e) => setCorroborateBy(e.target.value)}
                                placeholder="Agent id"
                                className="bg-card border border-border/70 rounded-xl px-2 py-1 text-xs w-28"
                              />
                              <Btn
                                onClick={() => void onSubstrateCorroborate(detailRecord.id)}
                                disabled={actionBusy}
                              >
                                Corroborate
                              </Btn>
                              {detailRecord.category === "procedural" && (
                                <>
                                  <Btn
                                    onClick={() => void onSubstrateOutcome(detailRecord.id, true)}
                                    disabled={actionBusy}
                                  >
                                    Outcome +1
                                  </Btn>
                                  <Btn
                                    variant="danger"
                                    onClick={() => void onSubstrateOutcome(detailRecord.id, false)}
                                    disabled={actionBusy}
                                  >
                                    Outcome -1
                                  </Btn>
                                </>
                              )}
                              <Btn
                                variant="danger"
                                onClick={() => void onSubstrateForget(detailRecord.id)}
                                disabled={actionBusy}
                              >
                                <Trash2 className="size-3.5" /> Soft-forget
                              </Btn>
                            </div>
                          )}
                          {substrateDetail.recent_traces.length > 0 ? (
                            <ul className="space-y-1">
                              {substrateDetail.recent_traces.slice(0, 8).map((trace) => (
                                <li
                                  key={`${trace.at}-${trace.rank}-${trace.query}`}
                                  className="text-xs text-muted-foreground"
                                >
                                  #{trace.rank} “{trace.query}”{" "}
                                  {trace.at ? `· ${timeText(trace.at)}` : ""}
                                </li>
                              ))}
                            </ul>
                          ) : (
                            <p className="text-xs text-muted-foreground">
                              No recall traces for this record yet.
                            </p>
                          )}
                          {substrateDetail.associations.length > 0 && (
                            <ul className="space-y-1">
                              {substrateDetail.associations.slice(0, 8).map((edge) => (
                                <li
                                  key={`${edge.to}-${edge.kind}`}
                                  className="text-xs text-muted-foreground"
                                >
                                  {edge.kind} → {edge.to} ({edge.confidence.toFixed(2)})
                                </li>
                              ))}
                            </ul>
                          )}
                        </div>
                      </SettingsCard>
                    )}
                  </SectionTabPanel>
                )}

                {substrateTab === "write" && (
                  <SectionTabPanel
                    label={SUBSTRATE_TAB_LABELS.write}
                    active={true}
                    className="space-y-4"
                  >
                    <SettingsCard
                      title="Remember & reconcile"
                      description="Writes through the calibration gate and reconciles same-about facts automatically."
                    >
                      <div className="space-y-2.5 py-3">
                        <div className="grid grid-cols-2 gap-2">
                          <select
                            value={subRememberPillar}
                            onChange={(e) => setSubRememberPillar(e.target.value)}
                            className={inputCls}
                            aria-label="Remember pillar"
                          >
                            {[
                              "experiential",
                              "authoritative",
                              "elaboration",
                              "reflection",
                              "consolidation",
                            ].map((p) => (
                              <option key={p} value={p}>
                                {p}
                              </option>
                            ))}
                          </select>
                          <select
                            value={subRememberCategory}
                            onChange={(e) => setSubRememberCategory(e.target.value)}
                            className={inputCls}
                            aria-label="Remember category"
                          >
                            {[
                              "knowledge",
                              "episodic",
                              "identity",
                              "context",
                              "instructions",
                              "procedural",
                              "case",
                              "summary",
                            ].map((c) => (
                              <option key={c} value={c}>
                                {c}
                              </option>
                            ))}
                          </select>
                        </div>
                        <div className="grid grid-cols-[2fr_1fr] gap-2">
                          <input
                            value={subRememberAbout}
                            onChange={(e) => setSubRememberAbout(e.target.value)}
                            placeholder="Subject / about key (optional)"
                            className={inputCls}
                          />
                          <input
                            value={subRememberConfidence}
                            onChange={(e) => setSubRememberConfidence(e.target.value)}
                            placeholder="Confidence (0-1)"
                            className={inputCls}
                          />
                        </div>
                        <div className="flex gap-2">
                          <input
                            value={subRememberContent}
                            onChange={(e) => setSubRememberContent(e.target.value)}
                            placeholder="Fact, episode, or procedure content…"
                            className={inputCls}
                          />
                          <Btn
                            onClick={() => void onSubstrateRemember()}
                            disabled={actionBusy || !subRememberContent.trim()}
                          >
                            <Plus className="size-3.5" /> Write
                          </Btn>
                        </div>
                      </div>
                    </SettingsCard>

                    <SettingsCard
                      title="Strategy preset recall"
                      description="One-query BM25 + HNSW + graph + reinforcement recall with per-type presets."
                    >
                      <div className="space-y-2.5 py-3">
                        <div className="flex flex-wrap gap-2 items-center">
                          <select
                            value={subRecallStrategy}
                            onChange={(e) => setSubRecallStrategy(e.target.value)}
                            className={inputCls}
                            aria-label="Recall strategy preset"
                          >
                            {[
                              "adaptive",
                              "semantic",
                              "episodic",
                              "procedural",
                              "prospective",
                              "reflective",
                              "graph",
                              "uncertainty",
                            ].map((s) => (
                              <option key={s} value={s}>
                                {s}
                              </option>
                            ))}
                          </select>
                          <label className="flex items-center gap-1.5 text-xs text-muted-foreground">
                            <input
                              type="checkbox"
                              checked={subRecallUncertain}
                              onChange={(e) => setSubRecallUncertain(e.target.checked)}
                            />
                            Include uncertain
                          </label>
                        </div>
                        <div className="flex gap-2">
                          <input
                            value={subRecallQuery}
                            onChange={(e) => setSubRecallQuery(e.target.value)}
                            onKeyDown={(e) => e.key === "Enter" && void onSubstrateRecall()}
                            placeholder="Search canonical substrate…"
                            className={inputCls}
                          />
                          <Btn
                            onClick={() => void onSubstrateRecall()}
                            disabled={actionBusy || !subRecallQuery.trim()}
                          >
                            <Search className="size-3.5" /> Recall
                          </Btn>
                        </div>
                        {subRecallHits.length > 0 && (
                          <ul className="space-y-1 pt-1">
                            {subRecallHits.slice(0, 5).map((hit) => (
                              <li
                                key={hit.record_id}
                                className="rounded-lg border border-border/50 px-2.5 py-1.5 text-xs"
                              >
                                <div className="flex items-center justify-between gap-2">
                                  <span className="min-w-0 font-medium truncate">{hit.text}</span>
                                  <div className="flex items-center gap-1.5 shrink-0">
                                    <Badge tone="blue">{hit.score.toFixed(2)}</Badge>
                                    <button
                                      type="button"
                                      onClick={() => void onRecallFeedback(true)}
                                      className="text-xs px-1.5 py-0.5 rounded border border-agent-status-online/30 text-agent-status-online hover:bg-agent-status-online/10"
                                      aria-label="Upvote (+1 helpful)"
                                    >
                                      +1
                                    </button>
                                    <button
                                      type="button"
                                      onClick={() => void onRecallFeedback(false)}
                                      className="text-xs px-1.5 py-0.5 rounded border border-border/60 text-muted-foreground hover:bg-muted"
                                      aria-label="Downvote (0 unhelpful)"
                                    >
                                      0
                                    </button>
                                  </div>
                                </div>
                                <p className="text-xs text-muted-foreground">
                                  {hit.pillar} · {hit.category} ·{" "}
                                  {hit.confidence == null
                                    ? "conf not reported"
                                    : `conf ${hit.confidence.toFixed(2)}`}
                                </p>
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                    </SettingsCard>

                    <SettingsCard
                      title="Sensory frame promotion"
                      description="Promote sensory frames into episodic memory records (`POST /api/memory/substrate/sensory/promote`)"
                    >
                      <div className="space-y-3 py-3">
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-xs font-semibold">Frame</span>
                          <Badge tone="purple">sensory &rarr; episodic</Badge>
                        </div>
                        <div className="grid grid-cols-1 sm:grid-cols-[1fr_8rem_5rem_5rem] gap-2">
                          <input
                            value={sensoryFrameId}
                            onChange={(e) => setSensoryFrameId(e.target.value)}
                            placeholder="Frame ID (e.g. frame_vision_01)"
                            className={inputCls}
                            aria-label="Sensory frame id"
                          />
                          <select
                            value={sensoryModality}
                            onChange={(e) => setSensoryModality(e.target.value)}
                            className="bg-card border border-border/70 rounded-xl px-2.5 py-2 text-xs"
                            aria-label="Sensory modality"
                          >
                            <option value="text">text</option>
                            <option value="vision">vision</option>
                            <option value="audio">audio</option>
                            <option value="action">action</option>
                            <option value="perception">perception</option>
                          </select>
                          <input
                            value={sensoryImportance}
                            onChange={(e) => setSensoryImportance(e.target.value)}
                            placeholder="Importance"
                            className={inputCls}
                            aria-label="Sensory importance"
                          />
                          <input
                            value={sensorySalience}
                            onChange={(e) => setSensorySalience(e.target.value)}
                            placeholder="Salience"
                            className={inputCls}
                            aria-label="Sensory salience"
                          />
                        </div>
                        <div className="flex gap-2">
                          <input
                            value={sensoryContent}
                            onChange={(e) => setSensoryContent(e.target.value)}
                            onKeyDown={(e) => e.key === "Enter" && void onPromoteSensory()}
                            placeholder="Frame observation content or summary to promote…"
                            className={inputCls}
                            aria-label="Sensory frame content"
                          />
                          <Btn
                            onClick={() => void onPromoteSensory()}
                            disabled={
                              actionBusy || !sensoryFrameId.trim() || !sensoryContent.trim()
                            }
                          >
                            <Plus className="size-3.5" /> Promote
                          </Btn>
                        </div>
                      </div>
                    </SettingsCard>
                  </SectionTabPanel>
                )}

                {substrateTab === "coordination" && (
                  <SectionTabPanel
                    label={SUBSTRATE_TAB_LABELS.coordination}
                    active={true}
                    className="space-y-4"
                  >
                    <SettingsCard title={`Swarm blackboard (${bbSection})`}>
                      <div className="space-y-2.5 py-3">
                        <div className="flex items-center justify-between">
                          <span className="text-xs font-semibold">Section entries</span>
                          <Btn
                            variant="danger"
                            onClick={() => void onClearBlackboard()}
                            disabled={actionBusy || bbEntries.length === 0}
                          >
                            Clear section
                          </Btn>
                        </div>
                        <div className="grid grid-cols-[1fr_1fr_2fr_auto] gap-2">
                          <input
                            value={bbSection}
                            onChange={(e) => setBbSection(e.target.value)}
                            placeholder="Section"
                            className={inputCls}
                          />
                          <input
                            value={bbKey}
                            onChange={(e) => setBbKey(e.target.value)}
                            placeholder="Key"
                            className={inputCls}
                          />
                          <input
                            value={bbValue}
                            onChange={(e) => setBbValue(e.target.value)}
                            placeholder="Note value"
                            className={inputCls}
                          />
                          <Btn
                            onClick={() => void onPostBlackboard()}
                            disabled={actionBusy || !bbKey.trim() || !bbValue.trim()}
                          >
                            Post
                          </Btn>
                        </div>
                        <StateBoundary
                          error={
                            auxErrors.blackboard
                              ? `Blackboard section could not be read — shown empty, not confirmed empty. (${auxErrors.blackboard})`
                              : null
                          }
                          empty={bbEntries.length === 0}
                          emptyState={
                            <p className="text-xs text-muted-foreground">
                              No live entries in section “{bbSection}”.
                            </p>
                          }
                          onRetry={() => void loadSubstrateAuxiliary()}
                        >
                          <ul className="space-y-1">
                            {bbEntries.slice(0, 6).map((entry) => (
                              <li
                                key={entry.id || entry.key}
                                className="rounded-lg border border-border/50 px-2.5 py-1.5 text-xs"
                              >
                                <span className="font-mono text-xs text-agent-accent-8">
                                  {entry.key}
                                </span>
                                <span className="ml-2 text-muted-foreground">
                                  by {entry.written_by}
                                </span>
                                <pre className="mt-1 text-xs text-muted-foreground overflow-x-auto">
                                  {JSON.stringify(entry.payload)}
                                </pre>
                              </li>
                            ))}
                          </ul>
                        </StateBoundary>
                      </div>
                    </SettingsCard>

                    <SettingsCard title="Parametric model registry">
                      <div className="space-y-2 py-3">
                        <div className="flex items-center justify-between">
                          <span className="text-xs font-semibold">Registered models</span>
                          <Badge tone={auxErrors.parametric ? "gray" : "blue"}>
                            {auxErrors.parametric
                              ? "not reported"
                              : `${parametricEntries.length} models`}
                          </Badge>
                        </div>
                        {auxErrors.parametric && (
                          <ErrorBox
                            message={`Parametric registry could not be read — not confirmed empty. (${auxErrors.parametric})`}
                            onRetry={() => void loadSubstrateAuxiliary()}
                          />
                        )}
                        <div className="grid grid-cols-2 gap-2">
                          <input
                            value={paramModelId}
                            onChange={(e) => setParamModelId(e.target.value)}
                            placeholder="Model id (required)"
                            className={inputCls}
                          />
                          <input
                            value={paramModelName}
                            onChange={(e) => setParamModelName(e.target.value)}
                            placeholder="Model name"
                            className={inputCls}
                          />
                          <input
                            value={paramProvider}
                            onChange={(e) => setParamProvider(e.target.value)}
                            placeholder="Provider"
                            className={inputCls}
                          />
                          <div className="flex gap-2">
                            <input
                              value={paramVersion}
                              onChange={(e) => setParamVersion(e.target.value)}
                              placeholder="Version"
                              className={inputCls}
                            />
                            <Btn
                              onClick={() => void onUpsertParametric()}
                              disabled={actionBusy || !paramModelId.trim()}
                            >
                              Register
                            </Btn>
                          </div>
                        </div>
                        {parametricEntries.length > 0 && (
                          <ul className="space-y-1">
                            {parametricEntries.slice(0, 4).map((item) => (
                              <li key={item.record_id} className="text-xs text-muted-foreground">
                                <span className="text-foreground font-medium">
                                  {item.model_name ?? item.model_id}
                                </span>
                                {item.provider ? ` · ${item.provider}` : ""}
                                {item.version ? ` (${item.version})` : ""}
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                    </SettingsCard>

                    <SettingsCard
                      title="Dedicated due intentions"
                      description="Prospective intentions due for execution (`GET /api/memory/substrate/prospective/due`)"
                    >
                      <div className="space-y-2.5 py-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <Badge tone={dueIntentions.length > 0 ? "amber" : "gray"}>
                            {dueIntentions.length} due
                          </Badge>
                          <Btn onClick={() => void loadDueIntentionsList()} disabled={actionBusy}>
                            <RefreshCw className="size-3.5" /> Refresh
                          </Btn>
                        </div>
                        <StateBoundary
                          error={
                            auxErrors.due
                              ? `Due intentions could not be read — not confirmed empty. (${auxErrors.due})`
                              : null
                          }
                          empty={dueIntentions.length === 0}
                          emptyState={
                            <p className="text-xs text-muted-foreground">
                              No due prospective intentions pending at this time.
                            </p>
                          }
                          onRetry={() => void loadDueIntentionsList()}
                        >
                          <div className="panel-scroll-contain space-y-2 max-h-60 overflow-y-auto">
                            {dueIntentions.map((item) => (
                              <div
                                key={item.id}
                                className="cv-auto-row rounded-xl border border-border/60 bg-background/50 p-2.5 space-y-1"
                              >
                                <div className="flex items-center justify-between gap-2 flex-wrap">
                                  <div className="flex items-center gap-1.5 flex-wrap">
                                    <Badge tone="blue">{item.pillar}</Badge>
                                    <Badge tone="gray">{item.category}</Badge>
                                    <Badge tone={item.state === "active" ? "amber" : "green"}>
                                      {item.state}
                                    </Badge>
                                    {item.about && (
                                      <span className="text-xs text-muted-foreground">
                                        about: {item.about}
                                      </span>
                                    )}
                                  </div>
                                  {item.valid_until && (
                                    <span className="text-xs text-agent-status-attention font-mono">
                                      deadline: {timeText(item.valid_until)}
                                    </span>
                                  )}
                                </div>
                                <p className="text-xs font-medium text-foreground">
                                  {item.content || "Intention not reported"}
                                </p>
                                <div className="flex items-center justify-between text-xs text-muted-foreground">
                                  <span>id: {item.id}</span>
                                  <span>Created: {timeText(item.created_at)}</span>
                                </div>
                              </div>
                            ))}
                          </div>
                        </StateBoundary>
                      </div>
                    </SettingsCard>
                  </SectionTabPanel>
                )}

                {substrateTab === "maintenance" && (
                  <SectionTabPanel
                    label={SUBSTRATE_TAB_LABELS.maintenance}
                    active={true}
                    className="space-y-4"
                  >
                    <SettingsCard
                      title="Lifecycle watermark & supervision"
                      description="Durable watermark in _lifecycle_watermark blackboard section · survives restart"
                    >
                      <div className="space-y-2 py-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <Badge
                            tone={
                              auxErrors.watermark ? "gray" : lifecycleWatermark ? "green" : "gray"
                            }
                          >
                            {auxErrors.watermark
                              ? "not reported"
                              : lifecycleWatermark
                                ? `${lifecycleWatermark.passes_completed} passes`
                                : "idle / unstamped"}
                          </Badge>
                          <div className="flex items-center gap-2">
                            <input
                              value={watermarkWorkspace}
                              onChange={(e) => setWatermarkWorkspace(e.target.value)}
                              placeholder="Workspace"
                              className="bg-card border border-border/70 rounded-xl px-2.5 py-1 text-xs w-32"
                              aria-label="Watermark workspace"
                            />
                            <Btn onClick={() => void loadWatermark()} disabled={watermarkLoading}>
                              <RefreshCw
                                className={`size-3.5 ${watermarkLoading ? "animate-spin" : ""}`}
                              />{" "}
                              Refresh
                            </Btn>
                            <Btn
                              onClick={() => void onTriggerLifecyclePass()}
                              disabled={actionBusy}
                            >
                              <Zap className="size-3.5" /> Run Pass
                            </Btn>
                          </div>
                        </div>

                        {auxErrors.watermark ? (
                          <ErrorBox
                            message={`Lifecycle watermark could not be read — not confirmed idle. (${auxErrors.watermark})`}
                            onRetry={() => void loadSubstrateAuxiliary()}
                          />
                        ) : lifecycleWatermark ? (
                          <div className="space-y-2">
                            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                              <div className="rounded-xl border border-border/50 bg-background/50 p-2.5">
                                <p className="text-xs text-muted-foreground uppercase tracking-wide">
                                  Owner / Workspace
                                </p>
                                <p className="text-xs font-semibold text-foreground truncate">
                                  {lifecycleWatermark.owner || "default"} /{" "}
                                  {lifecycleWatermark.workspace || "default"}
                                </p>
                              </div>
                              <div className="rounded-xl border border-border/50 bg-background/50 p-2.5">
                                <p className="text-xs text-muted-foreground uppercase tracking-wide">
                                  Passes Completed
                                </p>
                                <p className="text-xs font-semibold text-foreground">
                                  {lifecycleWatermark.passes_completed}
                                </p>
                              </div>
                              <div className="rounded-xl border border-border/50 bg-background/50 p-2.5">
                                <p className="text-xs text-muted-foreground uppercase tracking-wide">
                                  Last Pass At
                                </p>
                                <p
                                  className="text-xs font-semibold text-foreground truncate"
                                  title={lifecycleWatermark.last_pass_at}
                                >
                                  {timeText(lifecycleWatermark.last_pass_at)}
                                </p>
                              </div>
                              <div className="rounded-xl border border-border/50 bg-background/50 p-2.5">
                                <p className="text-xs text-muted-foreground uppercase tracking-wide">
                                  Dispatched Intentions
                                </p>
                                <p className="text-xs font-semibold text-foreground">
                                  {lifecycleWatermark.last_dispatched_intentions?.length ?? 0}
                                </p>
                              </div>
                            </div>

                            {lifecycleWatermark.last_dispatched_intentions &&
                              lifecycleWatermark.last_dispatched_intentions.length > 0 && (
                                <div className="text-xs text-muted-foreground">
                                  <span className="font-medium text-foreground">
                                    Recently dispatched intentions:{" "}
                                  </span>
                                  {lifecycleWatermark.last_dispatched_intentions.join(", ")}
                                </div>
                              )}

                            {lifecycleWatermark.last_report && (
                              <div className="rounded-xl border border-border/40 bg-muted/20 p-2.5 text-xs text-muted-foreground space-y-1">
                                <div className="flex flex-wrap gap-x-4 gap-y-1">
                                  <span>
                                    Due intentions:{" "}
                                    <strong className="text-foreground">
                                      {lifecycleWatermark.last_report.due_intentions ?? 0}
                                    </strong>
                                  </span>
                                  <span>
                                    Reflections committed:{" "}
                                    <strong className="text-foreground">
                                      {lifecycleWatermark.last_report.reflections_committed ?? 0}
                                    </strong>
                                  </span>
                                  <span>
                                    Open uncertainties:{" "}
                                    <strong className="text-foreground">
                                      {lifecycleWatermark.last_report.open_uncertainties ?? 0}
                                    </strong>
                                  </span>
                                  <span>
                                    Elaborated:{" "}
                                    <strong className="text-foreground">
                                      {lifecycleWatermark.last_report.elaborated_records ?? 0}
                                    </strong>
                                  </span>
                                  <span>
                                    Watermark saved:{" "}
                                    <strong className="text-foreground">
                                      {lifecycleWatermark.last_report.watermark_saved
                                        ? "yes"
                                        : "no"}
                                    </strong>
                                  </span>
                                </div>
                              </div>
                            )}
                          </div>
                        ) : (
                          <p className="text-xs text-muted-foreground">
                            No durable lifecycle watermark recorded yet. Watermarks are persisted
                            automatically after each supervised pass.
                          </p>
                        )}
                      </div>
                    </SettingsCard>

                    <SettingsCard
                      title="Portable Substrate Bundle"
                      description="Export & import signed cryptographic substrate bundles with SHA-256 verification and calibration gating."
                    >
                      <div className="space-y-3 py-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <span className="text-xs font-semibold">Bundle payload</span>
                          <div className="flex items-center gap-2">
                            <label className="flex items-center gap-1 text-xs text-muted-foreground">
                              <input
                                type="checkbox"
                                checked={bundleDryRun}
                                onChange={(e) => setBundleDryRun(e.target.checked)}
                              />
                              Dry-run
                            </label>
                            <Btn onClick={() => void onExportBundle()} disabled={actionBusy}>
                              Export
                            </Btn>
                            <Btn
                              onClick={() => void onImportBundle()}
                              disabled={actionBusy || !bundleJsonText.trim()}
                            >
                              Import
                            </Btn>
                          </div>
                        </div>
                        <textarea
                          value={bundleJsonText}
                          onChange={(e) => setBundleJsonText(e.target.value)}
                          placeholder="Substrate bundle JSON payload..."
                          rows={4}
                          className={`${inputCls} font-mono text-xs`}
                          aria-label="Substrate bundle JSON"
                        />
                        {bundleImportReport && (
                          <div className="rounded-xl border border-border/40 bg-muted/20 p-2.5 text-xs text-muted-foreground space-y-1">
                            <div className="flex flex-wrap gap-x-4 gap-y-1">
                              <span>
                                Committed:{" "}
                                <strong className="text-foreground">
                                  {bundleImportReport.committed}
                                </strong>
                              </span>
                              <span>
                                Superseded:{" "}
                                <strong className="text-foreground">
                                  {bundleImportReport.superseded}
                                </strong>
                              </span>
                              <span>
                                Skipped:{" "}
                                <strong className="text-foreground">
                                  {bundleImportReport.skipped}
                                </strong>
                              </span>
                              <span>
                                Uncertainties:{" "}
                                <strong className="text-foreground">
                                  {bundleImportReport.uncertain_gated}
                                </strong>
                              </span>
                              <span>
                                Relations:{" "}
                                <strong className="text-foreground">
                                  {bundleImportReport.relations_restored}
                                </strong>
                              </span>
                              <span>
                                Parametric:{" "}
                                <strong className="text-foreground">
                                  {bundleImportReport.parametric_restored}
                                </strong>
                              </span>
                            </div>
                          </div>
                        )}
                      </div>
                    </SettingsCard>

                    <SettingsCard
                      title="Strategy Benchmark"
                      description="Profile recall strategies across candidate volume, precision, and latency distributions."
                    >
                      <div className="space-y-3 py-3">
                        <div className="flex items-center justify-between gap-2 flex-wrap">
                          <span className="text-xs font-semibold">Latest report</span>
                          <Btn onClick={() => void onRunBenchmark()} disabled={actionBusy}>
                            <Zap className="size-3.5" /> Benchmark
                          </Btn>
                        </div>
                        {benchmarkReport ? (
                          <div className="panel-scroll-contain space-y-2 max-h-60 overflow-y-auto">
                            <div className="flex items-center justify-between text-xs text-muted-foreground">
                              <span>
                                Evaluated{" "}
                                <strong className="text-foreground">
                                  {benchmarkReport.strategies_evaluated}
                                </strong>{" "}
                                strategies
                              </span>
                              <Badge tone="blue">
                                p50: {benchmarkReport.latency_p50_ms.toFixed(1)}ms · p95:{" "}
                                {benchmarkReport.latency_p95_ms.toFixed(1)}ms
                              </Badge>
                            </div>
                            <div className="flex items-center gap-4 text-xs font-semibold text-foreground">
                              <span>
                                Precision@1: {(benchmarkReport.precision_at_1 * 100).toFixed(0)}%
                              </span>
                              <span>
                                Recall@K: {(benchmarkReport.recall_at_k * 100).toFixed(0)}%
                              </span>
                            </div>
                            <div className="space-y-1 pt-1">
                              {benchmarkReport.entries.map((entry) => (
                                <div
                                  key={entry.strategy}
                                  className="rounded-xl border border-border/50 bg-background/50 p-2 text-xs"
                                >
                                  <div className="flex items-center justify-between">
                                    <span className="font-semibold text-foreground capitalize">
                                      {entry.strategy}
                                    </span>
                                    <span className="text-xs text-muted-foreground">
                                      {entry.latency_ms.toFixed(1)}ms
                                    </span>
                                  </div>
                                  <div className="mt-1 flex items-center gap-2 text-xs text-muted-foreground">
                                    <span>query: &ldquo;{entry.query}&rdquo;</span>
                                    <Badge tone={entry.hit_at_1 ? "green" : "gray"}>
                                      hit@1: {entry.hit_at_1 ? "yes" : "no"}
                                    </Badge>
                                    <Badge tone={entry.hit_at_k ? "green" : "gray"}>
                                      hit@k: {entry.hit_at_k ? "yes" : "no"}
                                    </Badge>
                                  </div>
                                </div>
                              ))}
                            </div>
                          </div>
                        ) : (
                          <p className="text-xs text-muted-foreground">
                            No benchmark run recorded yet. Click &ldquo;Benchmark&rdquo; to profile
                            all recall strategies against current corpus.
                          </p>
                        )}
                      </div>
                    </SettingsCard>
                  </SectionTabPanel>
                )}
              </SectionTabPanel>
            )}

            {tab === "facts" && (
              <SectionTabPanel label={TAB_LABELS.facts} active={true} className="space-y-4">
                <SettingsCard
                  title="New fact"
                  description="Creates a semantic fact through POST /api/memory/cognitive/semantic."
                >
                  <div className="py-3">
                    <Field label="Add a fact" hint="A short sentence the runtime should remember.">
                      <div className="flex gap-2">
                        <input
                          value={draftFact}
                          onChange={(e) => setDraftFact(e.target.value)}
                          onKeyDown={(e) => e.key === "Enter" && void onAddFact()}
                          placeholder="Type a fact to remember…"
                          className={inputCls}
                          aria-label="New memory fact"
                        />
                        <Btn onClick={() => void onAddFact()} disabled={!draftFact.trim()}>
                          <Plus className="size-3.5" /> Remember
                        </Btn>
                      </div>
                    </Field>
                  </div>
                </SettingsCard>

                <SettingsCard
                  title="Stored facts"
                  description="Flat semantic facts the runtime returned."
                >
                  <div className="py-3">
                    <StateBoundary
                      error={
                        factsError
                          ? `Memory facts unavailable — failed to load, not empty. (${factsError})`
                          : null
                      }
                      empty={facts.length === 0}
                      emptyState={
                        <EmptyState
                          title="No facts stored"
                          hint="The runtime returned an empty semantic-facts list."
                        />
                      }
                      onRetry={() => void loadAll()}
                    >
                      <div className="space-y-2">
                        {facts.map((fact) => (
                          <div
                            key={fact.id}
                            className="cv-auto-row rounded-xl border border-border/60 bg-card px-4 py-2.5 flex items-center gap-2"
                          >
                            <span className="flex-1 text-xs">
                              {fact.content || "Content not reported"}
                            </span>
                            <button
                              type="button"
                              onClick={() => onDeleteFact(fact.id)}
                              className="text-muted-foreground hover:text-destructive p-1"
                              aria-label="Forget"
                            >
                              <Trash2 className="size-3.5" />
                            </button>
                          </div>
                        ))}
                      </div>
                    </StateBoundary>
                  </div>
                </SettingsCard>
              </SectionTabPanel>
            )}
          </>
        )}

        <ConfirmDialog
          open={pendingConfirm !== null}
          title={pendingConfirm?.title ?? "Confirm action"}
          {...(pendingConfirm?.description ? { description: pendingConfirm.description } : {})}
          confirmLabel={pendingConfirm?.confirmLabel ?? "Confirm"}
          destructive={pendingConfirm?.destructive ?? false}
          onCancel={() => setPendingConfirm(null)}
          onConfirm={async () => {
            if (!pendingConfirm) return;
            await pendingConfirm.run();
            setPendingConfirm(null);
          }}
        />
      </div>
    </div>
  );
}
