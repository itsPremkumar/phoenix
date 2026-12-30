"use client";

import {
  Activity,
  AlertTriangle,
  BarChart3,
  Bot,
  Clock,
  Layers,
  RefreshCw,
  Send,
  ShieldAlert,
  Users,
} from "lucide-react";
import React, { useCallback, useEffect, useRef, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { PageHeader, PageTabs, SettingsCard, StateBoundary } from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  Notice,
  SkeletonList,
  StatCard,
} from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  type Analytics,
  agreeingMembers,
  type ContributionDraft,
  closeRoomConfirmation,
  closeWarRoom,
  contributeToWarRoom,
  contributionProblems,
  createWarRoom,
  EMPTY_CONTRIBUTION,
  evaluateWarRoom,
  fetchTriggerPolicy,
  fetchWarRoom,
  fetchWarRoomAnalytics,
  fetchWarRooms,
  fetchWarRoomTranscript,
  formatDuration,
  type MemberReceipt,
  type QuorumDecision,
  type RunListItem,
  type StageResult,
  statusTone,
  summariseRun,
  TAINT_BADGE,
  type Transcript,
  type TriggerDecision,
  type TriggerPolicy,
  taintedReceipts,
  unmetStages,
  VERIFICATION_BADGE,
  type Verification,
  WAR_ROOM_POLICIES,
  WAR_ROOM_STANCES,
  type WarRoomPolicy,
  type WarRoomRun,
  type WarRoomStance,
} from "@/lib/war-room";

type SubTab = "runs" | "analytics" | "trigger";

/** Rendering order for the three surfaces. */
const SUBTABS: readonly SubTab[] = ["runs", "analytics", "trigger"];

/**
 * Operator-facing labels. The ids are route-ish tokens (`trigger`), which read
 * as raw identifiers in a button; the third one especially is not self-
 * explanatory as a bare word beside two nouns.
 */
const SUBTAB_LABELS: Record<SubTab, string> = {
  runs: "Runs",
  analytics: "Analytics",
  trigger: "Trigger Policy",
};

/**
 * What each quorum policy token means, in words.
 *
 * Taken from the repository's own rule (`quorum_met` in
 * phoenix-storage-contracts `war_rooms.rs`): a policy counts SUPPORTING
 * contributions against every contribution in the round.
 */
const POLICY_HINTS: Record<WarRoomPolicy, string> = {
  any: "at least one contribution supports",
  majority: "more than half of the contributions support",
  supermajority: "at least two thirds support",
  all: "every contribution supports",
};

/** The explanation for a policy token, or `null` for a token this build does not know. */
export function policyHint(policy: string): string | null {
  return (WAR_ROOM_POLICIES as readonly string[]).includes(policy)
    ? POLICY_HINTS[policy as WarRoomPolicy]
    : null;
}

/**
 * What each stance does to the tally.
 *
 * Only `supports` counts toward quorum; every stance counts in the total the
 * policy is measured against, so an `opposes` or `unsure` row makes quorum
 * harder even though it never helps reach it.
 */
const STANCE_HINTS: Record<WarRoomStance, string> = {
  supports: "counts toward quorum",
  opposes: "counts in the total, not toward quorum",
  unsure: "counts in the total, not toward quorum",
};

/**
 * The War Room: what the deliberation engine actually did.
 *
 * The layout follows the research finding that multi-agent UI fails when
 * everything is crammed into a transcript (Claude Code issue #24537): the run
 * list, the cross-run analytics and the trigger policy each get their own
 * surface, and only the selected run's evidence is expanded.
 *
 * Three things this screen refuses to do:
 *  - it never calls a run "verified". A quorum established that agents agreed on
 *    a claim, which is a weaker and different statement;
 *  - it never hides dissent. A run that passed while a member was isolated says
 *    so in the summary line, not just in a tooltip;
 *  - it never renders an empty list when a read failed.
 */
export function WarRoomRunsSection() {
  const [subTab, setSubTab] = useState<SubTab>("runs");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [runs, setRuns] = useState<RunListItem[]>([]);
  const [selected, setSelected] = useState<RunListItem | null>(null);
  const [detail, setDetail] = useState<WarRoomRun | null>(null);
  const [transcript, setTranscript] = useState<Transcript | null>(null);
  const [transcriptError, setTranscriptError] = useState<string | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  // Clicking run A and then B issues two reads; A's slower answer must not
  // land on B's selection and paint A's evidence under B's highlighted row.
  // Each open claims a generation and only the newest may write state.
  const detailGeneration = useRef(0);

  const [analytics, setAnalytics] = useState<Analytics | null>(null);
  const [analyticsError, setAnalyticsError] = useState<string | null>(null);
  const [policy, setPolicy] = useState<TriggerPolicy | null>(null);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const [probe, setProbe] = useState("");
  const [decision, setDecision] = useState<TriggerDecision | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [probing, setProbing] = useState(false);

  // Lifecycle writes: open a room, add a contribution, close it. Kept apart
  // from `error` so a refused write cannot blank the run that is still on
  // screen, and busy is the room id plus verb so one control locks at a time.
  const [createQuestion, setCreateQuestion] = useState("");
  const [createPolicy, setCreatePolicy] = useState<WarRoomPolicy>("any");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const [lifecycleBusy, setLifecycleBusy] = useState<string | null>(null);
  const [lifecycleError, setLifecycleError] = useState<string | null>(null);
  const [lifecycleReceipt, setLifecycleReceipt] = useState<string | null>(null);
  /** The close staged for confirmation; the shared ConfirmDialog owns the decision. */
  const [confirmingClose, setConfirmingClose] = useState(false);

  const loadIndex = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setRuns(await fetchWarRooms());
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useInitialLoad(loadIndex);

  const loadAnalytics = useCallback(async () => {
    setAnalyticsError(null);
    try {
      setAnalytics(await fetchWarRoomAnalytics());
    } catch (e) {
      setAnalyticsError(errMsg(e));
    }
  }, []);

  const loadPolicy = useCallback(async () => {
    setPolicyError(null);
    try {
      setPolicy(await fetchTriggerPolicy());
    } catch (e) {
      setPolicyError(errMsg(e));
    }
  }, []);

  useEffect(() => {
    if (subTab !== "analytics") return;
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await loadAnalytics();
    })();
  }, [subTab, loadAnalytics]);

  useEffect(() => {
    if (subTab !== "trigger") return;
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await loadPolicy();
    })();
  }, [subTab, loadPolicy]);

  const openRun = useCallback(async (item: RunListItem) => {
    const token = ++detailGeneration.current;
    setSelected(item);
    setDetail(null);
    setTranscript(null);
    setTranscriptError(null);
    setDetailError(null);
    setLifecycleError(null);
    setLifecycleReceipt(null);
    try {
      const next = await fetchWarRoom(item.run_id, item.room);
      if (detailGeneration.current !== token) return;
      setDetail(next);
    } catch (e) {
      if (detailGeneration.current !== token) return;
      setDetailError(errMsg(e));
      return;
    }
    try {
      const next = await fetchWarRoomTranscript(item.run_id, item.room);
      if (detailGeneration.current !== token) return;
      setTranscript(next);
    } catch (e) {
      if (detailGeneration.current !== token) return;
      // The transcript is evidence, not the run. A failed transcript read must
      // not blank out a run that loaded fine, and it must not render as "no
      // transcript was recorded" either: it degrades on its own, with its own
      // reason shown beside the run.
      setTranscript(null);
      setTranscriptError(errMsg(e));
    }
  }, []);

  const runProbe = useCallback(async () => {
    if (!probe.trim()) return;
    setProbing(true);
    setDecision(null);
    setProbeError(null);
    try {
      setDecision(await evaluateWarRoom(probe.trim(), true));
    } catch (e) {
      setProbeError(errMsg(e));
    } finally {
      setProbing(false);
    }
  }, [probe]);

  /**
   * Open a room from the form.
   *
   * The POST's own record is selected immediately, then the list is re-read,
   * so the row an operator clicks next is the one the server stored rather
   * than a client-side guess.
   */
  const createRoom = useCallback(
    async (event: React.FormEvent) => {
      event.preventDefault();
      const question = createQuestion.trim();
      if (!question || creating) return;
      setCreating(true);
      setCreateError(null);
      try {
        const created = await createWarRoom(question, createPolicy);
        setCreateQuestion("");
        await loadIndex();
        await openRun({ run_id: created.run_id, room: created.room, status: created.status });
      } catch (e) {
        setCreateError(errMsg(e));
      } finally {
        setCreating(false);
      }
    },
    [createQuestion, createPolicy, creating, loadIndex, openRun],
  );

  /** Re-read the selected room after a write, keeping the list in step. */
  const reloadSelected = useCallback(
    async (item: RunListItem) => {
      await loadIndex();
      await openRun(item);
    },
    [loadIndex, openRun],
  );

  /**
   * Post one contribution.
   *
   * Returns whether the server accepted it so the form can keep or clear its
   * draft: a refused write leaves every field exactly where it was.
   */
  const contribute = useCallback(
    async (draft: ContributionDraft): Promise<boolean> => {
      if (!selected || lifecycleBusy) return false;
      setLifecycleBusy("contribute");
      setLifecycleError(null);
      setLifecycleReceipt(null);
      try {
        const receipt = await contributeToWarRoom(selected.run_id, draft);
        await reloadSelected(selected);
        setLifecycleReceipt(
          receipt.agreed
            ? "Contribution recorded; quorum was met and the room closed."
            : `Contribution recorded${receipt.round == null ? "" : ` in round ${receipt.round}`}.`,
        );
        return true;
      } catch (e) {
        setLifecycleError(`Contribution refused — ${errMsg(e)}`);
        return false;
      } finally {
        setLifecycleBusy(null);
      }
    },
    [selected, lifecycleBusy, reloadSelected],
  );

  /** Close the selected room, after ConfirmDialog has taken the decision. */
  const closeRoom = useCallback(async () => {
    if (!selected || !detail || lifecycleBusy) return;
    setLifecycleBusy("close");
    setLifecycleError(null);
    setLifecycleReceipt(null);
    try {
      await closeWarRoom(selected.run_id);
      await reloadSelected(selected);
      setLifecycleReceipt("War room closed. The server now refuses further contributions.");
    } catch (e) {
      setLifecycleError(`Close failed — ${errMsg(e)}`);
    } finally {
      setLifecycleBusy(null);
      setConfirmingClose(false);
    }
  }, [selected, detail, lifecycleBusy, reloadSelected]);

  const selectTab = (id: string) => {
    const next = SUBTABS.find((tab) => tab === id);
    if (next) setSubTab(next);
  };

  // A count is only claimed when the list read succeeded: an unreachable route
  // must not render as a measured zero.
  const tabItems = [
    { id: "runs", label: SUBTAB_LABELS.runs, count: loading || error ? null : runs.length },
    { id: "analytics", label: SUBTAB_LABELS.analytics },
    { id: "trigger", label: SUBTAB_LABELS.trigger },
  ];

  // The detail boundary only offers Retry in its error state, which can only be
  // reached with a selected run; the guard keeps that callback total.
  const retrySelected = () => {
    if (selected) void openRun(selected);
  };

  const runsHeadingId = React.useId();
  const detailHeadingId = React.useId();

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Deliberation"
          description="Staged, clock-bounded group deliberation with a recorded quorum: open a room, watch its stages, and read what the engine decided."
          actions={
            <Btn variant="ghost" onClick={() => void loadIndex()} title="Re-read the run list">
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Deliberation views"
              items={tabItems}
              value={subTab}
              onChange={selectTab}
            />
          }
        />

        {error && <ErrorBox message={error} onRetry={() => void loadIndex()} />}

        {subTab === "runs" && (
          <div role="tabpanel" aria-label={SUBTAB_LABELS.runs} className="space-y-4">
            <CreateRoomForm
              question={createQuestion}
              policy={createPolicy}
              creating={creating}
              error={createError}
              onQuestion={setCreateQuestion}
              onPolicy={setCreatePolicy}
              onSubmit={(event) => void createRoom(event)}
            />

            <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.6fr)]">
              <section aria-labelledby={runsHeadingId} className="space-y-2">
                <h2 id={runsHeadingId} className="flex items-center gap-1.5 text-sm font-semibold">
                  <Layers className="size-3.5" /> Runs
                </h2>
                <StateBoundary
                  loading={loading}
                  empty={!error && runs.length === 0}
                  emptyState={
                    <EmptyState
                      title="No war room runs yet"
                      hint="Open one above, or let a model call the war_room tool / the auto-trigger decide one is warranted."
                    />
                  }
                  skeleton={<SkeletonList rows={5} />}
                >
                  <ul className="space-y-1.5">
                    {runs.map((item) => {
                      const active = selected?.run_id === item.run_id;
                      return (
                        <li key={`${item.room}/${item.run_id}`}>
                          <button
                            type="button"
                            onClick={() => void openRun(item)}
                            className={`w-full rounded-md border px-3 py-2 text-left ${
                              active
                                ? "border-primary/60 bg-primary/5"
                                : "border-border hover:border-primary/40"
                            }`}
                          >
                            <div className="flex items-center justify-between gap-2">
                              <span className="truncate text-sm font-medium">
                                {item.topic || item.run_id}
                              </span>
                              <Badge tone={toneFor(item.status)}>{item.status}</Badge>
                            </div>
                            <div className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                              <span className="inline-flex items-center gap-1">
                                <Clock className="size-3" />
                                {item.started_at || "no timestamp"}
                              </span>
                              {item.strategy && item.strategy !== "legacy_fixed" && (
                                <span>{item.strategy}</span>
                              )}
                              {item.tainted && (
                                <span className="inline-flex items-center gap-1 text-destructive">
                                  <ShieldAlert className="size-3" /> tainted
                                </span>
                              )}
                              {item.verification && (
                                <span className={VERIFICATION_BADGE[item.verification]}>
                                  {item.verification}
                                </span>
                              )}
                            </div>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                </StateBoundary>
              </section>

              <section aria-labelledby={detailHeadingId} className="min-w-0 space-y-2">
                <h2
                  id={detailHeadingId}
                  className="flex items-center gap-1.5 text-sm font-semibold"
                >
                  <Activity className="size-3.5" /> Run evidence
                </h2>
                <StateBoundary
                  loading={selected !== null && detail === null && detailError === null}
                  error={detailError}
                  empty={selected === null}
                  emptyState={
                    <EmptyState
                      title="Select a run"
                      hint="Stage-by-stage evidence, quorum tallies, dissent and the transcript appear here."
                    />
                  }
                  skeleton={<SkeletonList rows={6} />}
                  onRetry={retrySelected}
                >
                  {detail && (
                    <RunDetail
                      run={detail}
                      transcript={transcript}
                      transcriptError={transcriptError}
                      busy={lifecycleBusy}
                      lifecycleError={lifecycleError}
                      lifecycleReceipt={lifecycleReceipt}
                      onContribute={contribute}
                      onClose={() => setConfirmingClose(true)}
                    />
                  )}
                </StateBoundary>
              </section>
            </div>
          </div>
        )}

        {subTab === "analytics" && (
          <div role="tabpanel" aria-label={SUBTAB_LABELS.analytics}>
            <AnalyticsPanel
              analytics={analytics}
              error={analyticsError}
              onRetry={() => void loadAnalytics()}
            />
          </div>
        )}

        {subTab === "trigger" && (
          <div role="tabpanel" aria-label={SUBTAB_LABELS.trigger} className="space-y-4">
            <TriggerPolicyPanel
              policy={policy}
              error={policyError}
              onRetry={() => void loadPolicy()}
            />
            <SettingsCard
              title="Would a room open on this?"
              description="Read-only. Simulates the auto-trigger with it switched on, and changes no stored policy."
            >
              <div className="space-y-2 py-3">
                <Field label="Prompt">
                  <div className="flex gap-2">
                    <input
                      value={probe}
                      onChange={(e) => setProbe(e.target.value)}
                      placeholder="e.g. should we drop the prod table vs roll back"
                      className="flex-1 rounded-md border border-border bg-transparent px-2 py-1 text-sm"
                    />
                    <Btn onClick={() => void runProbe()} disabled={probing || !probe.trim()}>
                      {probing ? "Evaluating..." : "Evaluate"}
                    </Btn>
                  </div>
                </Field>
                {probeError && <ErrorBox message={probeError} />}
                {decision && <DecisionCard decision={decision} />}
              </div>
            </SettingsCard>
          </div>
        )}
      </div>

      <ConfirmDialog
        open={confirmingClose}
        onCancel={() => setConfirmingClose(false)}
        onConfirm={closeRoom}
        title="Close this war room?"
        description={detail ? closeRoomConfirmation(detail.topic, detail.run_id) : ""}
        confirmLabel="Close room"
        destructive
      />
    </div>
  );
}

// --- pieces ---------------------------------------------------------------

function toneFor(status: string): "green" | "amber" | "gray" | "red" {
  const tone = statusTone(status);
  if (tone === "ok") return "green";
  if (tone === "warn") return "amber";
  if (tone === "bad") return "red";
  return "gray";
}

/**
 * Open a room explicitly.
 *
 * Deliberately always open rather than behind a modal: the surface could read
 * rooms but had no create control at all, and a form hidden behind a
 * disclosure on a tab nobody opened is the same as not shipping it. The
 * question is the only required field; the policy is the rule the server uses
 * to decide when a contribution closes the room.
 */
function CreateRoomForm(props: {
  question: string;
  policy: WarRoomPolicy;
  creating: boolean;
  error: string | null;
  onQuestion: (value: string) => void;
  onPolicy: (value: WarRoomPolicy) => void;
  onSubmit: (event: React.FormEvent) => void;
}) {
  return (
    <SettingsCard
      title="Open a war room"
      description="Records a real room through POST /api/war-rooms. The quorum policy decides when contributions close it."
    >
      <form onSubmit={props.onSubmit} aria-label="Open a war room" className="space-y-2 py-3">
        <div className="flex flex-col gap-2 sm:flex-row">
          <input
            aria-label="War room question"
            value={props.question}
            onChange={(e) => props.onQuestion(e.target.value)}
            placeholder="What should be deliberated?"
            className="flex-1 rounded-md border border-border bg-transparent px-2 py-1 text-sm"
          />
          <select
            aria-label="Quorum policy"
            value={props.policy}
            onChange={(e) => {
              const next = WAR_ROOM_POLICIES.find((policy) => policy === e.target.value);
              if (next) props.onPolicy(next);
            }}
            className="rounded-md border border-border bg-transparent px-2 py-1 text-sm"
          >
            {WAR_ROOM_POLICIES.map((policy) => (
              <option key={policy} value={policy} title={POLICY_HINTS[policy]}>
                {policy}
              </option>
            ))}
          </select>
          <Btn variant="primary" type="submit" disabled={props.creating || !props.question.trim()}>
            {props.creating ? "Opening…" : "Open room"}
          </Btn>
        </div>
        <p className="text-xs text-muted-foreground">
          Quorum policy <span className="font-mono">{props.policy}</span>:{" "}
          {POLICY_HINTS[props.policy]}. Supporting contributions are counted against every
          contribution in the round.
        </p>
        {props.error && <ErrorBox message={props.error} />}
      </form>
    </SettingsCard>
  );
}

/**
 * Add one contribution to an open room.
 *
 * The draft is cleared only when the server accepted it: a refused write
 * leaves every field where it was, because a form that empties itself on a
 * 400 loses the text an operator has to fix. The author survives a successful
 * post since contributing several times as one person is the common case.
 */
function ContributionForm(props: {
  busy: boolean;
  onSubmit: (draft: ContributionDraft) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState<ContributionDraft>(EMPTY_CONTRIBUTION);
  const problems = contributionProblems(draft);
  const touched = draft.author.length > 0 || draft.body.length > 0;
  const set = (patch: Partial<ContributionDraft>) =>
    setDraft((current) => ({ ...current, ...patch }));

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (props.busy || problems.length > 0) return;
    const accepted = await props.onSubmit(draft);
    if (accepted) setDraft((current) => ({ ...EMPTY_CONTRIBUTION, author: current.author }));
  };

  return (
    <form
      onSubmit={(event) => void submit(event)}
      aria-label="Add a contribution"
      className="space-y-2"
    >
      <div className="flex flex-col gap-2 sm:flex-row">
        <input
          aria-label="Contribution author"
          value={draft.author}
          onChange={(e) => set({ author: e.target.value })}
          placeholder="author"
          className="rounded-md border border-border bg-transparent px-2 py-1 text-sm"
        />
        <select
          aria-label="Contribution stance"
          value={draft.stance}
          onChange={(e) => {
            const next = WAR_ROOM_STANCES.find((stance) => stance === e.target.value);
            if (next) set({ stance: next });
          }}
          className="rounded-md border border-border bg-transparent px-2 py-1 text-sm"
        >
          {WAR_ROOM_STANCES.map((stance) => (
            <option key={stance} value={stance} title={STANCE_HINTS[stance]}>
              {stance}
            </option>
          ))}
        </select>
        <Btn variant="primary" type="submit" disabled={props.busy || problems.length > 0}>
          {props.busy ? (
            "Contributing…"
          ) : (
            <>
              <Send className="size-3.5" /> Contribute
            </>
          )}
        </Btn>
      </div>
      <p className="text-xs text-muted-foreground">
        Stance <span className="font-mono">{draft.stance}</span>: {STANCE_HINTS[draft.stance]}.
      </p>
      <textarea
        aria-label="Contribution body"
        rows={2}
        value={draft.body}
        onChange={(e) => set({ body: e.target.value })}
        placeholder="Evidence, an objection, or a position…"
        className="w-full rounded-md border border-border bg-transparent px-2 py-1 text-sm"
      />
      {touched && problems.length > 0 && (
        <ul className="space-y-0.5 text-xs text-destructive">
          {problems.map((problem) => (
            <li key={problem}>{problem}</li>
          ))}
        </ul>
      )}
    </form>
  );
}

function RunDetail({
  run,
  transcript,
  transcriptError,
  busy,
  lifecycleError,
  lifecycleReceipt,
  onContribute,
  onClose,
}: {
  run: WarRoomRun;
  transcript: Transcript | null;
  transcriptError: string | null;
  busy: string | null;
  lifecycleError: string | null;
  lifecycleReceipt: string | null;
  onContribute: (draft: ContributionDraft) => Promise<boolean>;
  onClose: () => void;
}) {
  const unmet = unmetStages(run);
  const tainted = taintedReceipts(run);
  const agreeing = agreeingMembers(run);
  const dissentStages = Object.entries(run.minority_dissent ?? {});
  const lifecycle = run.lifecycle ?? "unknown";

  return (
    <div className="space-y-3">
      <div className="rounded-md border border-border p-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-semibold">{run.topic || run.run_id}</h3>
          <div className="flex items-center gap-1.5">
            <Badge
              tone={lifecycle === "open" ? "green" : lifecycle === "closed" ? "gray" : "amber"}
            >
              {lifecycle === "open"
                ? "open"
                : lifecycle === "closed"
                  ? "closed"
                  : "lifecycle unknown"}
            </Badge>
            <Badge tone={toneFor(run.status)}>{run.status}</Badge>
            {run.verification && <Badge tone="blue">{run.verification as Verification}</Badge>}
          </div>
        </div>
        <p className="mt-1 text-xs text-muted-foreground">{summariseRun(run)}</p>
        {run.strategy && run.strategy !== "legacy_fixed" && (
          <p className="mt-1 text-xs text-muted-foreground">
            <span className="font-medium">strategy:</span> {run.strategy}
            {run.strategy_rationale ? ` - ${run.strategy_rationale}` : ""}
          </p>
        )}
        {unmet.length > 0 && (
          <p className="mt-1 flex items-center gap-1 text-xs text-agent-status-attention">
            <AlertTriangle className="size-3" /> quorum not met at: {unmet.join(", ")}
          </p>
        )}
        {run.failure_reason && (
          <p className="mt-1 text-xs text-destructive">{run.failure_reason}</p>
        )}
        {(run.transcript_errors?.length ?? 0) > 0 && (
          <p className="mt-1 text-xs text-agent-status-attention">
            transcript faults recorded: {run.transcript_errors.length}
          </p>
        )}
        {(run.receipt_loss?.length ?? 0) > 0 && (
          <p className="mt-1 text-xs text-agent-status-attention">
            receipts that could not be persisted: {run.receipt_loss.length}
          </p>
        )}
      </div>

      <div className="rounded-md border border-border p-3">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h4 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
            Lifecycle
          </h4>
          {lifecycle === "open" && (
            <Btn
              variant="ghost"
              onClick={onClose}
              disabled={busy !== null}
              title="Close this room; the server then refuses further contributions"
            >
              {busy === "close" ? "Closing…" : "Close room"}
            </Btn>
          )}
        </div>
        {lifecycle === "open" ? (
          <ContributionForm busy={busy === "contribute"} onSubmit={onContribute} />
        ) : lifecycle === "closed" ? (
          <p className="text-xs text-muted-foreground">
            This room is closed. The server refuses further contributions, and the transcript stays
            readable.
          </p>
        ) : (
          <p className="text-xs text-muted-foreground">
            The room&apos;s lifecycle was not reported, so no write control is shown. Re-read the
            run to try again.
          </p>
        )}
        {lifecycleError && <ErrorBox message={lifecycleError} />}
        {lifecycleReceipt && <Notice message={lifecycleReceipt} />}
      </div>

      {run.synthesis && (
        <div className="rounded-md border border-border p-3">
          <h4 className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
            Synthesis
          </h4>
          <pre className="max-h-56 overflow-auto whitespace-pre-wrap text-xs">{run.synthesis}</pre>
        </div>
      )}

      {tainted.length > 0 && (
        <div className="rounded-md border border-destructive/40 bg-destructive/5 p-3">
          <h4 className="mb-1 flex items-center gap-1.5 text-xs font-semibold text-destructive">
            <ShieldAlert className="size-3.5" /> {tainted.length} contribution(s) matched an
            injection heuristic
          </h4>
          <p className="mb-2 text-xs text-destructive/80">
            These were redacted before re-entering another participant&apos;s prompt. The run cannot
            report a clean success while one is unaddressed.
          </p>
          <ul className="space-y-1">
            {tainted.map((receipt) => (
              <li key={`${receipt.stage}/${receipt.participant}`} className="text-xs">
                <span className="font-medium">{receipt.participant}</span> @ {receipt.stage}:{" "}
                <span className={TAINT_BADGE[receipt.taint]}>{receipt.taint}</span>
                {receipt.taint_categories.length > 0 && (
                  <span className="ml-1 text-muted-foreground">
                    ({receipt.taint_categories.join(", ")})
                  </span>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}

      {dissentStages.length > 0 && (
        <div className="rounded-md border border-agent-status-attention/40 bg-agent-status-attention/5 p-3">
          <h4 className="mb-1 text-xs font-semibold text-agent-status-attention">
            Preserved minority views
          </h4>
          <p className="mb-2 text-xs text-agent-status-attention/80">
            Non-agreeing positions are kept verbatim. A consensus number with the objection deleted
            is a quieter lie than no number at all.
          </p>
          <div className="space-y-2">
            {dissentStages.map(([stage, members]) => (
              <div key={stage}>
                <div className="text-xs font-medium">{stage}</div>
                {Object.entries(members).map(([member, text]) => (
                  <pre
                    key={member}
                    className="mt-1 max-h-32 overflow-auto whitespace-pre-wrap text-xs text-muted-foreground"
                  >
                    {`@${member}: ${text}`}
                  </pre>
                ))}
              </div>
            ))}
          </div>
        </div>
      )}

      {agreeing.length > 0 && (
        <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <Users className="size-3" /> agreed at least once: {agreeing.join(", ")}
        </p>
      )}

      <div className="space-y-2">
        {(run.stages ?? []).map((stage) => (
          <StageCard key={stage.name} stage={stage} />
        ))}
      </div>

      <div className="rounded-md border border-border p-3">
        <h4 className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
          Transcript
        </h4>
        {transcriptError ? (
          <ErrorBox
            message={`The transcript could not be read, so its messages are unknown rather than absent. (${transcriptError})`}
          />
        ) : !transcript ? (
          <p className="text-xs text-muted-foreground">No transcript available for this run.</p>
        ) : (
          <>
            <p className="mb-2 text-xs text-muted-foreground">
              {transcript.count} message(s)
              {transcript.gap_free ? " - sequence verified" : " - SEQUENCE GAP DETECTED"}
            </p>
            <ol className="max-h-72 space-y-1 overflow-auto">
              {transcript.messages.map((message, index) => (
                <li key={message.seq ?? index} className="text-xs">
                  <span className="text-muted-foreground">#{message.seq ?? index + 1}</span>{" "}
                  <span className="font-medium">{message.author ?? "?"}</span>{" "}
                  <span className="text-muted-foreground">[{message.kind ?? "?"}]</span>
                  <pre className="whitespace-pre-wrap text-muted-foreground">
                    {message.body ?? message.unparsed ?? ""}
                  </pre>
                </li>
              ))}
            </ol>
          </>
        )}
      </div>
    </div>
  );
}

function StageCard({ stage }: { stage: StageResult }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="rounded-md border border-border">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center justify-between gap-2 px-3 py-2 text-left"
      >
        <span className="flex items-center gap-2 text-sm font-medium">
          <Activity className="size-3.5" /> {stage.name}
        </span>
        <span className="flex items-center gap-1.5">
          {stage.quorum && (
            <Badge tone={stage.quorum.passed ? "green" : "amber"}>
              {stage.quorum.agree}/{stage.quorum.required_votes}
            </Badge>
          )}
          <Badge tone={toneFor(stage.status)}>{stage.status}</Badge>
        </span>
      </button>
      {open && (
        <div className="space-y-2 border-t border-border px-3 py-2">
          {stage.quorum && <QuorumCard quorum={stage.quorum} />}
          {stage.error && <p className="text-xs text-destructive">{stage.error}</p>}
          <ul className="space-y-1.5">
            {(stage.receipts ?? []).map((receipt) => (
              <ReceiptRow key={`${receipt.participant}-${receipt.seq}`} receipt={receipt} />
            ))}
          </ul>
          {stage.synthesis && (
            <pre className="max-h-40 overflow-auto whitespace-pre-wrap text-xs">
              {stage.synthesis}
            </pre>
          )}
        </div>
      )}
    </div>
  );
}

function QuorumCard({ quorum }: { quorum: QuorumDecision }) {
  const c = quorum.consensus;
  const hint = policyHint(quorum.policy);
  return (
    <div className="rounded border border-border p-2 text-xs">
      <div className="mb-1 font-medium">
        policy {quorum.policy}
        {hint ? ` (${hint})` : ""}, {quorum.agree} of {quorum.required_votes} required
        {quorum.engine_agrees_with_policy ? "" : " - ENGINE DISAGREES WITH POLICY"}
      </div>
      {c && (
        <>
          <div className="flex flex-wrap gap-3">
            <span className="text-agent-status-online">
              agreeing: {c.agreeing.join(", ") || "-"}
            </span>
            <span className="text-agent-status-attention">
              dissenting: {c.dissenting.join(", ") || "-"}
            </span>
            <span className="text-muted-foreground">isolated: {c.isolated.join(", ") || "-"}</span>
            <span className="text-muted-foreground">unparsed: {c.unparsed.join(", ") || "-"}</span>
          </div>
          {c.agreed_claims.length > 0 && (
            <p className="mt-1 text-muted-foreground">
              agreed claims: {c.agreed_claims.join(" | ")}
            </p>
          )}
          {c.correlation_adjusted && (
            <p className="mt-1 text-muted-foreground">
              correlated voters collapsed:{" "}
              {Object.entries(c.correlated_groups)
                .map(([model, members]) => `${model} (${members.join("+")})`)
                .join(", ")}
            </p>
          )}
        </>
      )}
      {quorum.collusion?.flagged && (
        <p className="mt-1 text-agent-status-attention">
          collusion signal: {quorum.collusion.reasons.join("; ")}
        </p>
      )}
    </div>
  );
}

function ReceiptRow({ receipt }: { receipt: MemberReceipt }) {
  const [open, setOpen] = useState(false);
  return (
    <li className="rounded border border-border">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center justify-between gap-2 px-2 py-1.5 text-left"
      >
        <span className="flex items-center gap-1.5 text-xs">
          <Bot className="size-3" /> {receipt.participant}
          {receipt.taint !== "clean" && (
            <span className={TAINT_BADGE[receipt.taint]}>{receipt.taint}</span>
          )}
        </span>
        <span className="flex items-center gap-1.5">
          <span className="text-xs text-muted-foreground">
            {formatDuration(receipt.duration_ms)}
          </span>
          <Badge
            tone={
              receipt.status === "contributed"
                ? "green"
                : receipt.status === "failed" || receipt.status === "timeout"
                  ? "red"
                  : "amber"
            }
          >
            {receipt.status}
          </Badge>
        </span>
      </button>
      {open && (
        <div className="px-2 pb-2">
          {receipt.claims.length > 0 && (
            <p className="mb-1 text-xs text-muted-foreground">
              claims: {receipt.claims.join(" | ")}
              {receipt.self_confidence != null && ` (self-reported ${receipt.self_confidence})`}
            </p>
          )}
          <pre className="max-h-40 overflow-auto whitespace-pre-wrap text-xs">
            {receipt.output || receipt.error}
          </pre>
        </div>
      )}
    </li>
  );
}

function AnalyticsPanel({
  analytics,
  error,
  onRetry,
}: {
  analytics: Analytics | null;
  error: string | null;
  onRetry: () => void;
}) {
  const duration = analytics ? durationTile(analytics.duration_seconds) : null;
  return (
    <StateBoundary
      loading={analytics === null && error === null}
      error={error}
      skeleton={<SkeletonList rows={4} />}
      onRetry={onRetry}
    >
      {analytics && duration && (
        <div className="space-y-4">
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <StatCard
              label="Runs"
              value={String(analytics.runs)}
              sub={`${analytics.unreadable} unreadable`}
            />
            <StatCard
              label="Tainted runs"
              value={String(analytics.tainted_runs)}
              sub="screened contributions flagged"
            />
            <StatCard
              label="Stages with dissent"
              value={String(analytics.stages_with_dissent)}
              sub="minority views preserved"
            />
            <StatCard label="Duration p95" value={duration.value} sub={duration.sub} />
          </div>
          <div className="grid gap-3 sm:grid-cols-2">
            <Distribution title="By status" data={analytics.by_status} />
            <Distribution title="By strategy" data={analytics.by_strategy} />
          </div>
        </div>
      )}
    </StateBoundary>
  );
}

/**
 * The duration tiles' words.
 *
 * A percentile over zero closed rooms is not "0ms": no duration exists to
 * summarise, so the tile must not present a measured zero. The server sends
 * `count` beside the percentiles; when it is zero (or absent) the tile says
 * so instead of printing a number it did not measure.
 */
export function durationTile(d: Analytics["duration_seconds"]): { value: string; sub: string } {
  if (!(d.count > 0)) {
    return {
      value: "not measured",
      sub: "no room has closed yet, so there is no duration to summarise",
    };
  }
  const rooms = `${d.count} closed room${d.count === 1 ? "" : "s"}`;
  return {
    value: formatDuration(d.p95 * 1000),
    sub: `p50 ${formatDuration(d.p50 * 1000)} · ${rooms}`,
  };
}

function Distribution({ title, data }: { title: string; data: Record<string, number> }) {
  const entries = Object.entries(data ?? {}).sort((a, b) => b[1] - a[1]);
  const total = entries.reduce((sum, [, count]) => sum + count, 0) || 1;
  return (
    <div className="rounded-md border border-border p-3">
      <h4 className="mb-2 flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
        <BarChart3 className="size-3.5" /> {title}
      </h4>
      {entries.length === 0 ? (
        <p className="text-xs text-muted-foreground">No runs recorded yet.</p>
      ) : (
        <ul className="space-y-1.5">
          {entries.map(([label, count]) => (
            <li key={label} className="text-xs">
              <div className="flex justify-between">
                <span>{label}</span>
                <span className="text-muted-foreground">{count}</span>
              </div>
              <div className="mt-0.5 h-1.5 rounded bg-muted">
                <div
                  className="h-1.5 rounded bg-muted-foreground"
                  style={{ width: `${Math.round((count / total) * 100)}%` }}
                />
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function TriggerPolicyPanel({
  policy,
  error,
  onRetry,
}: {
  policy: TriggerPolicy | null;
  error: string | null;
  onRetry: () => void;
}) {
  return (
    <StateBoundary
      loading={policy === null && error === null}
      error={error}
      skeleton={<SkeletonList rows={3} />}
      onRetry={onRetry}
    >
      {policy && (
        <SettingsCard
          title="Auto-trigger policy"
          description="Default off. Auto-opening a panel on every turn is worse than never opening one, so the thresholds are deliberately conservative and every refusal carries a named reason."
        >
          <div className="grid gap-2 py-3 sm:grid-cols-2 lg:grid-cols-3">
            <StatCard label="Enabled" value={policy.enabled ? "yes" : "no"} />
            <StatCard label="Min risk" value={policy.min_risk} />
            <StatCard label="Min difficulty" value={policy.min_difficulty} />
            <StatCard label="Cooldown" value={`${policy.cooldown_seconds}s`} />
            <StatCard label="Duplicate window" value={`${policy.duplicate_window_seconds}s`} />
            <StatCard label="Rooms per turn" value={String(policy.max_rooms_per_turn)} />
          </div>
          {policy.human_only_strategies.length > 0 && (
            <p className="py-3 text-xs text-muted-foreground">
              human-only strategies: {policy.human_only_strategies.join(", ")}
            </p>
          )}
        </SettingsCard>
      )}
    </StateBoundary>
  );
}

function DecisionCard({ decision }: { decision: TriggerDecision }) {
  return (
    <div
      className={`mt-3 rounded-md border p-3 text-xs ${
        decision.open_room
          ? "border-agent-status-online/40 bg-agent-status-online/5"
          : "border-border"
      }`}
    >
      <div className="mb-1 flex items-center gap-2">
        <Badge tone={decision.open_room ? "green" : "gray"}>
          {decision.open_room ? "would open" : "would not open"}
        </Badge>
        <span className="font-medium">gate: {decision.gate}</span>
      </div>
      <p className="text-muted-foreground">{decision.rationale}</p>
      <p className="mt-1 text-muted-foreground">
        difficulty {decision.difficulty}, risk {decision.risk}, strategy {decision.strategy}
        {decision.needs_confirmation && ", human confirmation required"}
        {decision.duplicate_of && `, reusing "${decision.duplicate_of}"`}
      </p>
      {decision.roster_models.length > 0 && (
        <p className="mt-1 text-muted-foreground">roster: {decision.roster_models.join(", ")}</p>
      )}
    </div>
  );
}
