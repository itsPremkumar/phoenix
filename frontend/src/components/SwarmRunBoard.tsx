"use client";

/**
 * SwarmRunBoard — coordinator swarms on the chat surface.
 *
 * A coordinator swarm executes in the Gateway's swarm runtime, which is a
 * different mechanism from in-turn delegation: no `task_*` stream event
 * describes it, so the existing SwarmBoard / SubagentList (which read the run
 * stream) stay silent about it. This board closes that gap honestly:
 *
 * - The chat surface is pinned-only. The owner-wide Gateway swarm list (the
 *   same source Team Ops reads, remapped through `swarmRunRows`) is opt-in via
 *   `showList`; with neither a pinned `swarmId` nor that flag the board renders
 *   nothing and starts no read, sweep or stream. Rows always come from server
 *   data, never model prose, so no board row can appear without a real server
 *   row behind it.
 * - It shows only swarms that have not reached a final verdict. A finished
 *   swarm disappears from chat; history and lifecycle controls stay in Team
 *   Ops, because this surface is deliberately read-only (no pause/resume/
 *   cancel here — two owners for one action is how their copies drift).
 * - Polling follows the Team Ops discipline exactly: every 3s only while at
 *   least one row is refreshable (nontermination excluding paused), never
 *   with an overlapping read, and a failed refresh keeps the previous rows
 *   visible and names the Gateway's reason instead of turning into an empty
 *   board.
 * - Pinned to one swarm it consumes that swarm's event stream
 *   (`GET /api/swarms/{id}/events/stream`), so a state change is read when the
 *   runtime records it rather than on the next sweep. The stream is a change
 *   notification — every frame just re-reads the detail — and the 3s sweep
 *   stays as a fallback whose reason is rendered when the stream fails. The
 *   list mode keeps the sweep because the stream route is per swarm.
 * - Expanding a row reads detail and metrics as two independent requests and
 *   reuses the Team Ops structue/telemetry projections verbatim.
 */

import { ChevronDown, ChevronRight, Layers3, ListChecks, Network, Users } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { SwarmOpsStrip } from "@/components/swarm-ops/SwarmOpsStrip";
import { pick } from "@/lib/http";
import { type SwarmEventGap, subscribeSwarmEvents } from "@/lib/swarm-events";
import {
  type SwarmRecoveryBanner,
  type SwarmRunRow,
  swarmRecoveryBanner,
  swarmRunRows,
} from "@/lib/swarm-run-board";
import {
  type SwarmStructureView,
  swarmModeBadge,
  swarmStructureView,
  swarmTelemetryView,
} from "@/lib/swarm-structure-view";
import {
  hasRefreshableSwarms,
  isTerminalSwarmStatus,
  listSwarms,
  swarmDetails,
  swarmMetrics,
  swarmProgress,
  swarmProgressLabel,
} from "@/lib/teamops";
import { followVisibility } from "@/lib/visibility";

interface SwarmRunBoardProps {
  /** Hand the operator to Team Ops, which owns every lifecycle control. */
  onOpenTeamOps?: () => void;
  /** Pin the board to one swarm (composer dispatch). */
  swarmId?: string | undefined;
  /**
   * Render the owner-wide swarm list. Off by default: the chat surface is
   * pinned-only, and only a Team Ops surface opts in.
   */
  showList?: boolean;
}

interface ExpandedState {
  detail: SwarmStructureView;
  structureError: string | null;
  metricError: string | null;
  telemetry: ReturnType<typeof swarmTelemetryView> | null;
  mode: ReturnType<typeof swarmModeBadge> | null;
}

/**
 * The sentence for one labelled hole in the event stream.
 *
 * The count is the server's own; an unreadable frame says so instead of
 * reading as "zero events skipped". A gap is a notice, not a failure: the
 * stream continues, and the existing refresh keeps the rows current.
 */
function gapNote(gap: SwarmEventGap): string {
  const count =
    gap.skipped === null
      ? "an unreadable number of events"
      : `${gap.skipped} ${gap.skipped === 1 ? "event" : "events"}`;
  const replay =
    gap.oldestReplayed === null
      ? ""
      : ` (the oldest event the journal could replay was #${gap.oldestReplayed})`;
  return `The live event stream for this swarm skipped ${count}${replay} — the rows below may be missing updates until the next refresh.`;
}

export function SwarmRunBoard({ onOpenTeamOps, swarmId, showList = false }: SwarmRunBoardProps) {
  const [rows, setRows] = useState<SwarmRunRow[]>([]);
  const [readError, setReadError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<ExpandedState | null>(null);
  const [streamFallback, setStreamFallback] = useState<{
    swarmId: string | null;
    reason: string;
  } | null>(null);
  const [streamGap, setStreamGap] = useState<{ swarmId: string | null; gap: SwarmEventGap } | null>(
    null,
  );
  const [_streamEndedTick, setStreamEndedTick] = useState(0);
  const [recovery, setRecovery] = useState<SwarmRecoveryBanner | null>(null);
  const loadingRef = useRef(false);
  const refreshTimer = useRef<number | null>(null);

  // Chat is pinned-only: with no pinned swarm and no explicit showList there is
  // nothing for this board to read, sweep or stream.
  const active = Boolean(swarmId) || showList;

  // When pinned to a single swarm (composer dispatch), read that swarm's
  // detail directly instead of the full list.
  const readList = useCallback(async () => {
    if (swarmId) {
      const detail = await swarmDetails(swarmId);
      const status = String(pick(detail, ["status", "state"], ""));
      const objective = String(pick(detail, ["objective", "goal"], ""));
      const mode = String(pick(detail, ["mode"], ""));
      const maxConcurrency =
        typeof detail["max_concurrency"] === "number" ? detail["max_concurrency"] : undefined;
      const progress = (detail["progress"] ?? undefined) as Record<string, number> | undefined;
      const row: SwarmRunRow = {
        id: swarmId,
        objective,
        status,
        paused: status === "paused",
        notStarted: status === "planning",
        progressLabel: swarmProgressLabel(swarmProgress(progress)),
        topology: mode,
        requestedConcurrency:
          typeof maxConcurrency === "number" && maxConcurrency > 0
            ? `ceiling ${maxConcurrency}`
            : "auto-sized",
      };
      return { rows: [row], recovery: null as SwarmRecoveryBanner | null };
    }
    const swarms = await listSwarms();
    return { rows: swarmRunRows(swarms), recovery: swarmRecoveryBanner(swarms) };
  }, [swarmId]);

  const applyList = useCallback(
    (read: { rows: SwarmRunRow[]; recovery: SwarmRecoveryBanner | null }) => {
      setRows(read.rows);
      setRecovery(read.recovery);
      setReadError(null);
    },
    [],
  );

  const failList = useCallback((e: unknown) => {
    // Keep the previous rows visible: a failed refresh must not read as
    // "nothing is running".
    setReadError(e instanceof Error ? e.message : String(e));
  }, []);

  const loadList = useCallback(async () => {
    if (!active || loadingRef.current) return;
    loadingRef.current = true;
    try {
      applyList(await readList());
    } catch (e) {
      failList(e);
    } finally {
      loadingRef.current = false;
      setLoaded(true);
    }
  }, [active, readList, applyList, failList]);

  useEffect(() => {
    if (!active) return undefined;
    let live = true;
    readList().then(
      (read) => {
        if (!live) return;
        applyList(read);
        setLoaded(true);
      },
      (e: unknown) => {
        if (!live) return;
        failList(e);
        setLoaded(true);
      },
    );
    return () => {
      live = false;
    };
  }, [active, readList, applyList, failList]);

  // Bursts collapse into one re-read: one event batch can carry a dozen
  // frames, and each one would otherwise trigger its own detail read.
  const scheduleRefresh = useCallback(() => {
    if (refreshTimer.current !== null) return;
    refreshTimer.current = window.setTimeout(() => {
      refreshTimer.current = null;
      void loadList();
    }, 200);
  }, [loadList]);
  useEffect(
    () => () => {
      if (refreshTimer.current !== null) window.clearTimeout(refreshTimer.current);
    },
    [],
  );

  const refreshable = hasRefreshableSwarms(rows.map((r) => ({ status: r.status })));
  // Pinned mode streams that swarm's events; a terminal row means the server
  // has nothing further to report on it. A paused swarm still streams, because
  // the resume event must arrive even though polling intentionally rests.
  const streaming = Boolean(swarmId) && !rows.some((r) => isTerminalSwarmStatus(r.status));
  useEffect(() => {
    if (!swarmId || !streaming) return;
    const handle = subscribeSwarmEvents(swarmId, {
      onEvent: scheduleRefresh,
      onGap: (gap) => {
        // A labelled hole in the journal: the server could not replay every
        // event after the resume cursor. Keep the notice visible where the
        // rows are; the frame still refreshed them above.
        setStreamGap({ swarmId: swarmId ?? null, gap });
      },
      onEnd: () => {
        // The server closed its observation window. Re-read first and only
        // then allow a re-subscribe — the effect's `streaming` gate decides
        // whether the swarm is still running; without this, a long swarm would
        // freeze silently after the server's window closed.
        void loadList().finally(() => setStreamEndedTick((t) => t + 1));
      },
      onError: (reason) => {
        setStreamFallback({ swarmId: swarmId ?? null, reason });
      },
    });
    return () => handle.close();
  }, [swarmId, streaming, loadList, scheduleRefresh]);

  // A fallback reason belongs to the swarm whose stream failed; pinning
  // another swarm must not inherit it, which is derived here instead of being
  // cleared by the subscription effect.
  const streamFallbackReason =
    streamFallback !== null && streamFallback.swarmId === (swarmId ?? null)
      ? streamFallback.reason
      : null;
  // The same rule for a labelled gap: it belongs to the swarm whose stream
  // reported it, so pinning another swarm cannot inherit the notice.
  const streamGapNotice =
    streamGap !== null && streamGap.swarmId === (swarmId ?? null) ? streamGap.gap : null;

  useEffect(() => {
    if (!active || !refreshable) return;
    // While the pinned swarm's event stream is healthy it IS the refresh
    // clock. The sweep runs only as a disclosed fallback once the stream has
    // failed (or in list mode, where there is no single swarm to stream).
    if (swarmId && streaming && !streamFallbackReason) return;
    // The sweep follows the window: paused while it is hidden (no row can be
    // seen), with one immediate re-read on show before the 3s cadence resumes.
    return followVisibility(
      () => window.setInterval(() => void loadList(), 3_000),
      () => void loadList(),
    );
  }, [active, refreshable, loadList, swarmId, streaming, streamFallbackReason]);

  const openId = expandedId;
  useEffect(() => {
    if (!openId) return;
    let cancelled = false;
    const loadExpanded = async () => {
      const [detail, metrics] = await Promise.allSettled([
        swarmDetails(openId),
        swarmMetrics(openId),
      ]);
      if (cancelled) return;
      // `undefined` on a rejection keeps the honest "could not be read" shape
      // from the projection itself — no hand-built placeholder rows.
      let structure: SwarmStructureView = swarmStructureView(undefined, undefined);
      let structureError: string | null = null;
      if (detail.status === "fulfilled") {
        structure = swarmStructureView(detail.value, undefined);
      } else {
        structureError =
          detail.reason instanceof Error ? detail.reason.message : String(detail.reason);
      }
      let metricError: string | null = null;
      let telemetry: ExpandedState["telemetry"] = null;
      if (metrics.status === "fulfilled") {
        telemetry = swarmTelemetryView(metrics.value);
      } else {
        metricError =
          metrics.reason instanceof Error ? metrics.reason.message : String(metrics.reason);
      }
      // The mode badge also carries the requested topology from the detail
      // read; on a metrics-only failure it still renders.
      const root =
        detail.status === "fulfilled"
          ? ((detail.value ?? {}) as Record<string, unknown>)
          : undefined;
      setExpanded({
        detail: structure,
        structureError,
        metricError,
        telemetry,
        mode: root ? swarmModeBadge(root["mode"]) : null,
      });
    };

    void loadExpanded();
    return () => {
      cancelled = true;
    };
  }, [openId]);

  if (!active) return null;
  if (!loaded) return null;
  if (rows.length === 0) {
    if (!readError) return null; // A successful read with nothing running hides the board.
    // A failed FIRST read must not read as "nothing is running": name the
    // reason and hand off to Team Ops. No auto-retry storms from chat; Team
    // Ops' own refresh and the next mount re-attempt.
    return (
      <div
        className="my-2 rounded-lg border border-border/60 bg-muted/20 px-2.5 py-2 text-[11px] text-muted-foreground"
        data-swarm-run-board
      >
        <p>
          The swarm list could not be read ({readError}) — this is not a claim that no swarm is
          running.
        </p>
        {onOpenTeamOps && (
          <button
            type="button"
            className="mt-0.5 underline decoration-border/60 underline-offset-2 hover:text-foreground"
            onClick={onOpenTeamOps}
          >
            controls &amp; history in Team Ops
          </button>
        )}
      </div>
    );
  }

  const modelNote =
    readError && rows.length > 0
      ? `The last swarm refresh failed (${readError}) — the rows below are the previous measured state, not a live answer.`
      : null;
  // A degraded stream is disclosed where the rows are, not buried: the reader
  // must know the board is on the 3s sweep, and why.
  const streamNote =
    swarmId && streaming && streamFallbackReason
      ? `The live event stream for this swarm failed (${streamFallbackReason}) — refreshing every 3 seconds instead.`
      : null;
  // A planning swarm was admitted but never started: it is non-terminal, so it
  // stays on the board, but the header must not count it as running.
  const notStarted = rows.filter((row) => row.notStarted).length;

  return (
    <div className="my-2 rounded-lg border border-border/60 bg-muted/20 p-2.5" data-swarm-run-board>
      <div className="mb-2 flex items-center gap-1.5 px-1 text-[11px] font-medium text-muted-foreground">
        <Network className="size-3.5" aria-hidden="true" />
        <span>
          {swarmId
            ? "Pinned swarm"
            : `Coordinator swarms · ${rows.length}${notStarted > 0 ? ` · ${notStarted} not started` : ""}`}
        </span>
        <span className="text-border/70">|</span>
        <button
          type="button"
          className="inline-flex items-center min-h-6 underline decoration-border/60 underline-offset-2 hover:text-foreground"
          onClick={onOpenTeamOps}
        >
          controls & history in Team Ops
        </button>
      </div>

      {modelNote && (
        <p className="px-1 pb-2 text-[11px] text-amber-600 dark:text-amber-400">{modelNote}</p>
      )}
      {streamNote && (
        <p
          className="px-1 pb-2 text-[11px] text-amber-600 dark:text-amber-400"
          data-swarm-stream-fallback
        >
          {streamNote}
        </p>
      )}
      {streamGapNotice && (
        <p
          className="px-1 pb-2 text-[11px] text-amber-600 dark:text-amber-400"
          data-swarm-stream-gap
        >
          {gapNote(streamGapNotice)}
        </p>
      )}
      {recovery && (
        <p
          className="px-1 pb-2 text-[11px] text-amber-600 dark:text-amber-400"
          data-swarm-recovery-banner
        >
          {recovery.count === 1 ? "1 swarm was" : `${recovery.count} swarms were`} parked by a
          process restart ({recovery.terminalReason}) — resume or abandon them in Team Ops.
        </p>
      )}

      <div className="space-y-1.5">
        {rows.map((row) => (
          <div
            key={row.id}
            className="rounded-md border border-border/50 bg-background/60 px-2.5 py-2"
          >
            <button
              type="button"
              className="flex w-full items-start gap-2 text-left"
              onClick={() => setExpandedId((cur) => (cur === row.id ? null : row.id))}
              aria-expanded={expandedId === row.id}
            >
              {expandedId === row.id ? (
                <ChevronDown
                  className="mt-0.5 size-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
              ) : (
                <ChevronRight
                  className="mt-0.5 size-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
              )}
              <Layers3
                className="mt-0.5 size-3.5 shrink-0 text-muted-foreground"
                aria-hidden="true"
              />
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[11px] font-medium">{row.objective}</span>
                <span className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-muted-foreground">
                  <span className="font-mono">{row.id}</span>
                  {/* status text is 10px — the -400 steps keep WCAG AA (4.5:1) on
                      the dark board; the -500 originals measured 2.65:1 for sky */}
                  <span className={row.paused ? "text-amber-400" : "text-sky-400"}>
                    {row.paused ? "paused" : row.status}
                  </span>
                  {row.topology && <span>{row.topology}</span>}
                  <span>{row.requestedConcurrency}</span>
                </span>
                <span className="mt-0.5 flex items-center gap-1 text-[11px] text-muted-foreground">
                  <ListChecks className="size-3" aria-hidden="true" />
                  {row.progressLabel}
                </span>
              </span>
            </button>

            {expandedId === row.id && (
              <div className="mt-2 space-y-2 border-t border-border/40 pt-2">
                <SwarmOpsStrip swarmId={row.id} />
                {expanded?.mode && (
                  <p className="text-[11px] text-muted-foreground">
                    Topology: <span className="font-mono">{expanded.mode.mode}</span> ·{" "}
                    {expanded.mode.note}
                  </p>
                )}
                {expanded?.structureError && (
                  <p className="text-[11px] text-red-500">
                    This swarm&apos;s task DAG could not be read ({expanded.structureError}).
                  </p>
                )}
                {expanded?.metricError && (
                  <p className="text-[11px] text-red-500">
                    This swarm&apos;s measured telemetry could not be read ({expanded.metricError}).
                  </p>
                )}
                {expanded?.detail.taskReadNote && !expanded.structureError && (
                  <p className="text-[11px] text-muted-foreground">
                    {expanded.detail.taskReadNote}
                  </p>
                )}
                {expanded && expanded.detail.tasks.length > 0 && (
                  <ul className="space-y-1 pl-1">
                    {expanded.detail.tasks.map((task) => (
                      <li key={task.taskId} className="flex items-center gap-1.5 text-[11px]">
                        <span
                          className={`size-1.5 shrink-0 rounded-full ${task.stateTone === "green" ? "bg-emerald-500" : task.stateTone === "red" ? "bg-red-500" : task.stateTone === "blue" ? "bg-sky-500" : task.stateTone === "amber" ? "bg-amber-500" : "bg-muted-foreground/40"}`}
                          aria-hidden="true"
                        />
                        <span className="truncate font-mono">{task.taskId}</span>
                        <span className="text-muted-foreground">· {task.stateNote}</span>
                        <span className="truncate text-muted-foreground">
                          · {task.objective ?? task.objectiveNote}
                        </span>
                      </li>
                    ))}
                  </ul>
                )}
                {expanded?.telemetry && (
                  <p className="flex items-start gap-1.5 text-[11px] text-muted-foreground">
                    <Users className="mt-0.5 size-3 shrink-0" aria-hidden="true" />
                    <span>
                      Parallelism: {expanded.telemetry.parallelism} · Meaningful completion:{" "}
                      {expanded.telemetry.completion} · Advisory risks:{" "}
                      {expanded.telemetry.riskSignals.length > 0
                        ? expanded.telemetry.riskSignals.join(", ")
                        : "none reported"}
                    </span>
                  </p>
                )}
              </div>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
