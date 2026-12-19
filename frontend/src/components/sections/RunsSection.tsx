"use client";

import type React from "react";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { listThreadRuns, cancelRun, formatTokenCount, type RunInfo } from "@/lib/runs";
import {
  fetchRunMessageCount,
  fetchWorkspaceChangesForRun,
  workspaceChangeCount,
  type RunMessageCount,
  type WorkspaceChanges,
} from "@/lib/runs-inspector";
import { EmptyState, Badge, Btn, SkeletonList } from "@/components/ui";
import { PageHeader, PageTabs, SettingsCard, StateBoundary, pageTabIds } from "@/components/patterns";
import { errMsg } from "@/lib/http";
import { absoluteStamp } from "@/lib/time";
import { AlertTriangle, Ban, Check, RefreshCw, FileDiff, MessagesSquare, Cpu } from "lucide-react";
import { RunInspectorSection } from "./RunInspectorSection";
import { RunReplayControls } from "./RunReplayControls";
import { RunUsagePanel } from "./RunUsagePanel";

/**
 * A tone for a run's own status word in the list.
 *
 * A failure is RED, and an unrecognised status is grey. These used to be the
 * same colour: the failure branch returned `undefined`, which the shared
 * `Badge` renders in its muted default — identical to the catch-all `gray` — so
 * a run that had errored and a status from a newer Gateway were
 * indistinguishable in the list an operator scans to find the failure.
 */
export function runListStatusTone(status: string): "green" | "blue" | "gray" | "red" {
  if (status === "success" || status === "completed") return "green";
  if (status === "running" || status === "pending") return "blue";
  if (status === "error" || status === "failed") return "red";
  return "gray";
}

/**
 * One run's row, as a pure render of a record the Gateway already returned.
 *
 * Extracted from the container so the honesty rules below can be asserted
 * against real markup rather than against the source of a component whose data
 * only arrives in an effect.
 *
 *  - **A missing creation time says so.** The row used to render `""` — a
 *    blank where a time belongs, which reads as "no delay" rather than "the
 *    Gateway sent no time".
 *  - **A missing token total says so.** `formatTokenCount(null)` is the `—`
 *    glyph, so the row used to print `— tokens` *and* "token totals not
 *    reported" in the same tile: two answers to one question, one of them a
 *    bare dash wearing a unit.
 *  - **The configured model is named as such.** `run.model` is the Alpha model
 *    name the run resolved to, not the provider that answered; saying only
 *    "model" let an operator read it as the latter.
 *  - **The card is a named control.** Its body is a native button carrying an
 *    `aria-label` that names the run, its status and when it started; the Stop
 *    control is a sibling, so a key aimed at it is never intercepted.
 */
export function RunListCard(props: {
  run: RunInfo;
  selected: boolean;
  /** The run whose stop request is in flight, so its control can disable. */
  cancelling: boolean;
  onSelect: (run: RunInfo) => void;
  onCancel: (run: RunInfo) => void;
}) {
  const r = props.run;
  return (
    <div
      className={`rounded-xl border bg-card p-3 transition-colors ${props.selected ? "border-primary ring-1 ring-primary/30" : "border-border/60 hover:border-primary/40"}`}
    >
      {/* The card body is a real button and the Stop control is its sibling,
          never a descendant: a key aimed at Stop can no longer be intercepted
          by the card, and a button no longer contains a button. Same split as
          the roster's AgentCard. */}
      <button
        type="button"
        onClick={() => props.onSelect(r)}
        aria-pressed={props.selected}
        aria-label={`Inspect run ${r.run_id}, status ${r.status}, created ${absoluteStamp(r.created_at) ?? "time not reported"}`}
        className="w-full cursor-pointer rounded-lg text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas"
      >
        <div className="flex items-center gap-2 flex-wrap">
          <Badge tone={runListStatusTone(r.status)}>{r.status}</Badge>
          <span className="text-xs font-mono text-muted-foreground" title={r.run_id}>
            {r.run_id.slice(0, 12)}…
          </span>
          <span
            className="text-xs text-muted-foreground ml-auto"
            title={absoluteStamp(r.created_at) ?? "the Gateway reported no creation time for this run"}
          >
            {absoluteStamp(r.created_at) ?? "created time not reported"}
          </span>
        </div>
        <div className="text-xs text-muted-foreground mt-1.5">
          {r.assistant_id || "agent"} • configured model{" "}
          <span
            className="font-mono"
            title="the Phoenix model name this run resolved to, not the provider that answered"
          >
            {r.model}
          </span>
          {r.error && <span className="text-destructive"> • {r.error.slice(0, 120)}</span>}
        </div>
        <div className="text-xs text-muted-foreground mt-1 flex items-center gap-1.5 flex-wrap">
          <Cpu className="size-3 text-primary" aria-hidden="true" />
          {r.total_tokens === null ? (
            <span className="italic">token totals not reported by this Gateway</span>
          ) : (
            <span className="font-mono" title={`${r.total_tokens} tokens, as reported by the Gateway on this run's record`}>
              {formatTokenCount(r.total_tokens)} tokens
            </span>
          )}
          {r.llm_call_count !== null && (
            <span className="font-mono" title="how many model responses this run recorded">
              • {r.llm_call_count} model calls
            </span>
          )}
        </div>
      </button>
      {(r.status === "running" || r.status === "pending") && (
        <div className="mt-2">
          <Btn
            variant="danger"
            onClick={() => props.onCancel(r)}
            disabled={props.cancelling}
            title={props.cancelling ? "The cancellation request is in flight" : `Ask the Gateway to stop run ${r.run_id}`}
          >
            <Ban className="size-3.5" /> {props.cancelling ? "Stopping…" : "Stop this run"}
          </Btn>
        </div>
      )}
    </div>
  );
}

type RunsTab = "history" | "active" | "inspector";

const RUNS_TABS: ReadonlyArray<{ id: RunsTab; label: string }> = [
  { id: "history", label: "Run history" },
  { id: "active", label: "Active runs" },
  { id: "inspector", label: "Inspector" },
];

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * The strip and its panels share one id base through `pageTabIds`, so each tab
 * controls a panel that actually exists and each panel is named by its tab.
 * Inactive panels are hidden, not unmounted: the embedded inspector's reads and
 * its half-read state survive a look at another tab.
 */
function RunsTabPanel(props: {
  id: RunsTab;
  active: boolean;
  baseId: string;
  children: React.ReactNode;
}) {
  const ids = pageTabIds(props.baseId, props.id);
  return (
    <div role="tabpanel" id={ids.panel} aria-labelledby={ids.tab} hidden={!props.active} className="space-y-4">
      {props.children}
    </div>
  );
}

/** One run list, shared by the history and active tabs. */
function RunCardList(props: {
  runs: RunInfo[];
  selected: RunInfo | null;
  cancelling: string | null;
  onSelect: (run: RunInfo) => void;
  onCancel: (run: RunInfo) => void;
}) {
  return (
    <div className="grid grid-cols-1 xl:grid-cols-2 gap-3">
      {props.runs.map((run) => (
        <RunListCard
          key={run.run_id}
          run={run}
          selected={props.selected?.run_id === run.run_id}
          cancelling={props.cancelling === run.run_id}
          onSelect={props.onSelect}
          onCancel={props.onCancel}
        />
      ))}
    </div>
  );
}

/**
 * The selected run's glance: the two tiles the list read can answer, above the
 * inspector that tells the full story.
 *
 * A failed read here must never render as "0 messages / 0 file changes", and
 * neither must an *unavailable* comparison: the boundary keeps a failure apart
 * from an absence of data, and the tiles keep a measured zero apart from an
 * unknown.
 */
function RunGlance(props: {
  run: RunInfo;
  detail: { messages: RunMessageCount; workspace: WorkspaceChanges } | null;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
}) {
  const detail = props.detail;
  /** The honest file-change count, or `null` when the Gateway could not say. */
  const changeCount = detail ? workspaceChangeCount(detail.workspace) : null;
  return (
    <SettingsCard title="At a glance" description="The full story is below.">
      <div className="py-3">
        <StateBoundary
          loading={props.loading || (detail === null && props.error === null)}
          error={props.error}
          onRetry={props.onRetry}
          skeleton={<SkeletonList rows={2} />}
        >
          {detail !== null && (
            <div className="space-y-2">
              {props.run.stop_reason && (
                <p className="text-xs text-muted-foreground">
                  Stop reason: <span className="font-mono">{props.run.stop_reason}</span>
                </p>
              )}
              <div className="grid grid-cols-2 gap-2">
                <fieldset
                  className="m-0 min-w-0 rounded-xl bg-muted/40 p-2.5 text-center border-0 p-0"
                  aria-label={
                    detail.messages.partial
                      ? `At least ${detail.messages.count} messages: the read stopped at its own cap, so this is a floor, not a total.`
                      : `${detail.messages.count} messages recorded by the Gateway for this run.`
                  }
                  title={
                    detail.messages.partial
                      ? `At least ${detail.messages.count} messages — this read stopped at its own cap, and the ordered transcript is in the run inspector below.`
                      : `${detail.messages.count} messages the Gateway recorded for this run`
                  }
                >
                  <MessagesSquare className="size-4 mx-auto text-primary" aria-hidden="true" />
                  {/*
                    A partial read is a floor, not a total: this endpoint pages
                    at 50 by default, so a bare read used to render "50
                    messages" for a run that recorded far more. The full,
                    ordered transcript is in the inspector below.
                  */}
                  <div className="text-sm font-bold mt-1">
                    {detail.messages.partial ? `${detail.messages.count}+` : detail.messages.count}
                  </div>
                  <div className="text-xs text-muted-foreground">
                    messages
                    {detail.messages.partial ? " (at least)" : ""}
                  </div>
                </fieldset>
                <fieldset
                  className="m-0 min-w-0 rounded-xl bg-muted/40 p-2.5 text-center border-0 p-0"
                  aria-label={
                    changeCount === null
                      ? detail.workspace.available === false
                        ? "File changes unknown: the Gateway could not compare this run's workspace snapshots, so the count is not zero."
                        : "File changes not reported by the Gateway."
                      : `${changeCount} file changes recorded by the Gateway for this run.`
                  }
                  title={
                    changeCount === null
                      ? detail.workspace.available === false
                        ? "The Gateway could not compare this run's workspace snapshots. That is not a measurement of zero changes."
                        : "The Gateway reported no file-change count for this run."
                      : `${changeCount} files changed, from the Gateway's before/after comparison of this run's workspace`
                  }
                >
                  <FileDiff className="size-4 mx-auto text-primary" aria-hidden="true" />
                  {/*
                    The Gateway answers a workspace comparison with
                    `available: false` when it could not make the comparison at
                    all, and that is NOT a measurement of zero changes — this
                    tile used to read "0 file changes" in that case.
                    `workspaceChangeCount` keeps the honest unknown out of the
                    number slot, and the words under it say which of the two
                    unknowns it is rather than printing a bare dash that could
                    be either.
                  */}
                  {changeCount === null ? (
                    <>
                      <div className="text-sm font-bold mt-1 text-agent-status-attention">unknown</div>
                      <div className="text-xs text-muted-foreground">
                        {detail.workspace.available === false
                          ? "comparison not available for this run"
                          : "file changes not reported"}
                      </div>
                    </>
                  ) : (
                    <>
                      <div className="text-sm font-bold mt-1">{changeCount}</div>
                      <div className="text-xs text-muted-foreground">file changes</div>
                    </>
                  )}
                </fieldset>
              </div>
            </div>
          )}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

export function RunsSection(props: { threadId: string | null }) {
  const [runs, setRuns] = useState<RunInfo[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<RunInfo | null>(null);
  // The list's own glance summary for the selected run. This is NOT the run's
  // story — that is <RunInspectorSection>'s job — but a failed read here must
  // still never render as "0 messages / 0 file changes", and neither must an
  // *unavailable* comparison.
  const [detail, setDetail] = useState<{ messages: RunMessageCount; workspace: WorkspaceChanges } | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  // The run whose stop request is in flight, so exactly one Stop control is
  // disabled at a time and a second click cannot send a second cancel.
  const [cancelling, setCancelling] = useState<string | null>(null);
  // What the Gateway actually said about the stop. Rendered in words; never
  // folded into the run's status, which only a re-read can change.
  const [cancelNotice, setCancelNotice] = useState<{ runId: string; message: string; ok: boolean } | null>(null);
  // The page's domains, navigated by PageTabs. The list opens first because it
  // is how an operator finds the run whose story they want.
  const [tab, setTab] = useState<RunsTab>("history");
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();
  // A run claims a generation, exactly as the chat transcript does. Clicking run
  // A and then run B let A's slower `Promise.all` land after B's, which painted
  // A's message and file counts under B's heading — two reads, one
  // confident-looking answer about the wrong run.
  const inspectGeneration = useRef(0);

  // A different conversation invalidates this page's per-thread view state.
  // Adjusting it during render (React's derived-state pattern) drops the old
  // rows before the new thread's read even starts.
  const [loadedThreadId, setLoadedThreadId] = useState(props.threadId);
  if (props.threadId !== loadedThreadId) {
    setLoadedThreadId(props.threadId);
    setTab("history");
    setSelected(null);
    setRuns([]);
    setDetail(null);
    setDetailError(null);
    setCancelNotice(null);
    setCancelling(null);
  }

  const load = useCallback(async () => {
    if (!props.threadId) return;
    setLoading(true);
    setError(null);
    try {
      setRuns(await listThreadRuns(props.threadId));
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [props.threadId]);

  useEffect(() => {
    // Invalidate any in-flight inspector read from the previous conversation.
    inspectGeneration.current += 1;
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  const inspect = async (run: RunInfo) => {
    if (!props.threadId) return;
    // Opening a run is a request for its story, and the story lives in the
    // Inspector tab; the list tabs stay one click away.
    setTab("inspector");
    const token = ++inspectGeneration.current;
    setSelected(run);
    setDetailLoading(true);
    setDetailError(null);
    try {
      const [messages, workspace] = await Promise.all([
        fetchRunMessageCount(props.threadId, run.run_id),
        fetchWorkspaceChangesForRun(props.threadId, run.run_id),
      ]);
      if (inspectGeneration.current !== token) return;
      setDetail({ messages, workspace });
    } catch (e) {
      // A failed detail fetch must never render as real 0/0/empty counts —
      // clear the detail and surface an explicit "failed to load" state.
      if (inspectGeneration.current !== token) return;
      setDetail(null);
      setDetailError(errMsg(e));
    } finally {
      if (inspectGeneration.current === token) setDetailLoading(false);
    }
  };

  /**
   * Ask the Gateway to stop a run, then re-read the list.
   *
   * No optimistic state: the run's status on screen is whatever the Gateway
   * last reported, and only a fresh list read changes it. The control is
   * disabled for the duration — a double-click must not send two cancels — and
   * a refusal is shown in words, never as a run that quietly kept going under a
   * stopped-looking button.
   */
  const onCancel = async (run: RunInfo) => {
    if (!props.threadId || cancelling === run.run_id) return;
    if (!window.confirm(`Stop run ${run.run_id.slice(0, 8)}…? The agent will halt safely.`)) return;
    setCancelling(run.run_id);
    setCancelNotice(null);
    try {
      await cancelRun(props.threadId, run.run_id);
      await load();
      setCancelNotice({
        runId: run.run_id,
        message: `The Gateway accepted the stop request for ${run.run_id.slice(0, 8)}…. Its status above is what the Gateway reported on the re-read that followed.`,
        ok: true,
      });
    } catch (e) {
      setCancelNotice({
        runId: run.run_id,
        message: `The Gateway refused to stop ${run.run_id.slice(0, 8)}…: ${errMsg(e)} The run's status is unchanged.`,
        ok: false,
      });
    } finally {
      setCancelling(null);
    }
  };

  const activeRuns = runs.filter((run) => run.status === "running" || run.status === "pending");
  const listAnswered = !loading && error === null;

  /* A count appears only when its read actually answered: an absent list is not
     a count of zero, and a stale count beside a failed read is not one either. */
  const tabCounts: Record<RunsTab, number | null> = {
    history: listAnswered ? runs.length : null,
    active: listAnswered ? activeRuns.length : null,
    inspector: null,
  };
  const tabItems = RUNS_TABS.map((item) => ({ id: item.id, label: item.label, count: tabCounts[item.id] }));

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = RUNS_TABS.find((item) => item.id === id);
    if (next) setTab(next.id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Runs"
          description="Every answer the agent gives is a run."
          actions={
            <Btn
              variant="ghost"
              onClick={() => void load()}
              disabled={!props.threadId || loading}
              title="Re-read this conversation's run list from the Gateway"
            >
              <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} />{" "}
              {loading ? "Refreshing…" : "Refresh"}
            </Btn>
          }
          tabs={
            props.threadId ? (
              <PageTabs
                id={tabsBaseId}
                aria-label="Run domains"
                items={tabItems}
                value={tab}
                onChange={selectTab}
                variant="underline"
                getPanelId={(tabId) => pageTabIds(tabsBaseId, tabId).panel}
              />
            ) : undefined
          }
        />

        {cancelNotice ? (
          <p
            className={`text-xs flex items-start gap-1.5 ${cancelNotice.ok ? "text-agent-status-online" : "text-destructive"}`}
          >
            {cancelNotice.ok ? (
              <Check className="size-3 mt-0.5 shrink-0" aria-hidden="true" />
            ) : (
              <AlertTriangle className="size-3 mt-0.5 shrink-0" aria-hidden="true" />
            )}
            {cancelNotice.message}
          </p>
        ) : null}

        {!props.threadId ? (
          <EmptyState title="No conversation selected" hint="Start or pick a chat first — its runs will appear here." />
        ) : (
          <>
            {/* ── The full list ─────────────────────────────────────────── */}
            <RunsTabPanel id="history" active={tab === "history"} baseId={tabsBaseId}>
              <SettingsCard
                title="Run history"
                description="Pick one to see its measured tokens and cost, replay it step by step (including an errors-only view), and the files it changed — or stop a run that is still going."
              >
                <div className="py-3">
                  <StateBoundary
                    loading={loading}
                    error={error}
                    empty={runs.length === 0}
                    emptyState={
                      <EmptyState
                        title="No runs yet"
                        hint="Send a message in Chat and each agent response will be listed here."
                      />
                    }
                    skeleton={<SkeletonList rows={5} />}
                    onRetry={() => void load()}
                  >
                    <RunCardList
                      runs={runs}
                      selected={selected}
                      cancelling={cancelling}
                      onSelect={(run) => void inspect(run)}
                      onCancel={(run) => void onCancel(run)}
                    />
                  </StateBoundary>
                </div>
              </SettingsCard>
            </RunsTabPanel>

            {/* ── The runs still going ──────────────────────────────────── */}
            <RunsTabPanel id="active" active={tab === "active"} baseId={tabsBaseId}>
              <SettingsCard
                title="Active runs"
                description="Runs the Gateway still reports as running or pending. Stopping one sends the same request as the history list; its status changes only on a re-read."
              >
                <div className="py-3">
                  <StateBoundary
                    loading={loading}
                    error={error}
                    empty={activeRuns.length === 0}
                    emptyState={
                      <EmptyState
                        title="No active runs"
                        hint="Nothing is running or pending right now. Every run stays in Run history."
                      />
                    }
                    skeleton={<SkeletonList rows={3} />}
                    onRetry={() => void load()}
                  >
                    <RunCardList
                      runs={activeRuns}
                      selected={selected}
                      cancelling={cancelling}
                      onSelect={(run) => void inspect(run)}
                      onCancel={(run) => void onCancel(run)}
                    />
                  </StateBoundary>
                </div>
              </SettingsCard>
            </RunsTabPanel>

            {/* ── One run's story ───────────────────────────────────────── */}
            <RunsTabPanel id="inspector" active={tab === "inspector"} baseId={tabsBaseId}>
              {!selected ? (
                <EmptyState title="Select a run" hint="Click any run in Run history or Active runs to inspect it." />
              ) : (
                <>
                  <RunGlance
                    run={selected}
                    detail={detail}
                    loading={detailLoading}
                    error={
                      detailError ? (
                        `Couldn't load this run's detail — messages/file changes are unavailable, not zero. (${detailError})`
                      ) : null
                    }
                    onRetry={() => void inspect(selected)}
                  />
                  {/* The run's full story: the prompt, every tool call with its
                      resolved status, the event timeline, the delivery receipt,
                      and the tokens. */}
                  <RunInspectorSection threadId={props.threadId} runId={selected.run_id} showPicker={false} />
                  <RunUsagePanel threadId={props.threadId} runId={selected.run_id} run={selected} />
                  <RunReplayControls threadId={props.threadId} runId={selected.run_id} />
                </>
              )}
            </RunsTabPanel>
          </>
        )}
      </div>
    </div>
  );
}
