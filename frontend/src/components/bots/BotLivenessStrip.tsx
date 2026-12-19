"use client";

import type React from "react";
import {
  Activity,
  AlertTriangle,
  Bot,
  Circle,
  Gauge,
  Moon,
  TimerOff,
  TriangleAlert,
} from "lucide-react";
import { ErrorBox } from "@/components/ui";
import {
  healthCountsFromRows,
  measuredFleetHealthScore,
  type BotHealthRow,
  type FleetHealthSummary,
} from "@/lib/bot-working-status";

/**
 * The fleet liveness strip: the server's own verdict about each bot, summed.
 *
 * This is a *different strip* from `FleetHealthBar` and they must not merge.
 * `FleetHealthBar` counts registry fields on the roster the client already has
 * (total / active / paused / reputation / tasks); this one reports what
 * `alpha.bots.health` measures — heartbeats, leases, stalls. A fleet where
 * every bot's registry `status` says "active" can still be entirely stalled,
 * and only the second strip can say so.
 *
 * Three states, three renderings, and the strip owns all of them:
 * loading → an `aria-busy` skeleton with no number in it; failed → the server's
 * own reason with a retry; ok → the counters, each `—` with a labelled reason
 * when the server sent none. A count the server did not report is never `0`.
 *
 * When the overview carries its per-bot rows, the counters and the score are
 * counted from those rows instead of the summary block: the two travel as
 * separate fields, and a summary can arrive stale (a proxy, a cached envelope,
 * an older Gateway) beside fresh rows. The rows are the measurements, so the
 * strip can never print "Healthy 13" above thirteen bots whose heartbeat is
 * null. A score is shown only when at least one row carries a heartbeat.
 */

export interface BotLivenessStripProps {
  state: "loading" | "error" | "ok";
  overview?: {
    summary: FleetHealthSummary;
    fleet_health_score: number | null;
    timestamp: string | null;
    stalled_workers: Array<{
      bot_name: string | null;
      active_task_id: string | null;
    }> | null;
    /**
     * The per-bot rows the summary is supposed to be counted from. When
     * present and non-empty they are the strip's source of truth.
     */
    bots?: readonly BotHealthRow[] | null;
  } | null;
  reason?: string | undefined;
  onRetry?: () => void;
  /**
   * How many bots have a run in flight right now, from the run store.
   *
   * `"loading"` / `"unavailable"` are states, not numbers: a read that has not
   * landed and a read that failed are neither of them "0 bots working", which
   * would claim the store measured an idle fleet.
   */
  workingCount?: number | null | "loading" | "unavailable";
  workingReason?: string | null;
}

/** One count cell. `value === null` renders a dash plus the words, never 0. */
function Count(props: {
  label: string;
  value: number | null;
  icon: React.ReactNode;
  tone?: string;
}) {
  const reported = props.value !== null;
  return (
    <div className="rounded-xl border border-border/60 bg-card px-3 py-2.5 flex items-center gap-2.5">
      <div
        className={`size-8 rounded-lg flex items-center justify-center ${props.tone ?? "bg-muted text-foreground"}`}
      >
        {props.icon}
      </div>
      <div className="min-w-0">
        <div className="text-sm font-bold leading-none">
          {reported ? (
            props.value
          ) : (
            <span title="The Gateway did not report this counter">—</span>
          )}
        </div>
        <div className="text-xs text-muted-foreground mt-1 truncate">
          {reported ? props.label : `${props.label} — not reported`}
        </div>
      </div>
    </div>
  );
}

export function BotLivenessStrip({
  state,
  overview,
  reason,
  onRetry,
  workingCount,
  workingReason,
}: BotLivenessStripProps) {
  if (state === "loading") {
    return (
      <div className="grid grid-cols-2 sm:grid-cols-7 gap-2" aria-busy="true">
        {Array.from({ length: 7 }, (_, slot) => slot).map((slot) => (
          <div
            key={slot}
            className="rounded-xl border border-border/60 bg-card px-3 py-2.5 animate-pulse"
          >
            <div className="h-4 rounded bg-muted w-10" />
            <div className="h-2.5 rounded bg-muted w-16 mt-2" />
          </div>
        ))}
      </div>
    );
  }

  if (state === "error" || !overview) {
    return (
      <ErrorBox
        message={`Liveness report unavailable — ${reason ?? "the Gateway did not answer"}. Cards below show their presence reading only.`}
        onRetry={onRetry}
      />
    );
  }

  // The rows are the measurements; the summary is a pre-counted field that can
  // travel stale beside them. Whenever rows are present they win, so the strip
  // cannot print a counter its own rows contradict.
  const rows = overview.bots ?? [];
  const rowCounts = rows.length > 0 ? healthCountsFromRows(rows) : null;
  const s: FleetHealthSummary & { idle: number | null } = rowCounts ?? {
    ...overview.summary,
    idle: null,
  };
  // A score is only meaningful over measured heartbeats. With none in the
  // rows, the number the Gateway may still send (1.00 in the reported case) is
  // not shown at all - it would claim the heartbeat side was read.
  const score = rowCounts
    ? measuredFleetHealthScore(rows)
    : overview.fleet_health_score;
  const stalledNames = overview.stalled_workers?.map((w) => w.bot_name)
    .filter((n): n is string => typeof n === "string" && n.length > 0);
  // Every row is accounted for: the grid has cells for healthy/stale/stalled/
  // dead/sleeping/idle, and anything else (paused, suspended, archived, or a
  // liveness word this build cannot read - including a null heartbeat whose
  // timestamp was unreadable) is named here rather than silently missing from
  // a total that still counts it.
  const unshownStates: string[] = rowCounts
    ? [
        rowCounts.paused > 0 ? `${rowCounts.paused} paused` : null,
        rowCounts.suspended > 0 ? `${rowCounts.suspended} suspended` : null,
        rowCounts.archived > 0 ? `${rowCounts.archived} archived` : null,
        rowCounts.unclassified > 0
          ? `${rowCounts.unclassified} with no readable liveness state`
          : null,
      ].filter((line): line is string => line !== null)
    : [
        (s.suspended ?? 0) > 0 ? `${s.suspended} suspended` : null,
        (s.archived ?? 0) > 0 ? `${s.archived} archived` : null,
      ].filter((line): line is string => line !== null);

  return (
    <div className="space-y-2" data-liveness-strip="">
      <div className="grid grid-cols-2 sm:grid-cols-7 gap-2">
        <Count
          label="Healthy"
          value={s.healthy}
          icon={<Activity className="size-4" />}
          // Green is a claim of health, so it is only painted when the count is
          // a measured positive: a green "0" would still read as an all-clear.
          tone={
            s.healthy !== null && s.healthy > 0
              ? "bg-agent-status-online/10 text-agent-status-online"
              : "bg-muted text-muted-foreground"
          }
        />
        <Count
          label="Stale"
          value={s.stale}
          icon={<TimerOff className="size-4" />}
          tone="bg-agent-status-attention/10 text-agent-status-attention"
        />
        <Count
          label="Stalled"
          value={s.stalled}
          icon={<TriangleAlert className="size-4" />}
          tone="bg-destructive/10 text-destructive"
        />
        <Count
          label="No heartbeat"
          value={s.dead}
          icon={<AlertTriangle className="size-4" />}
          tone="bg-muted text-muted-foreground"
        />
        <Count
          label="Sleeping"
          value={s.sleeping}
          icon={<Moon className="size-4" />}
          tone="bg-muted text-muted-foreground"
        />
        <Count
          label="Idle"
          value={s.idle}
          icon={<Circle className="size-4" />}
          tone="bg-muted text-muted-foreground"
        />
        <Count
          label="Bots seen"
          value={s.total}
          icon={<Bot className="size-4" />}
          tone="bg-primary/10 text-primary"
        />
      </div>
      <div className="flex items-center gap-2 flex-wrap text-xs text-muted-foreground">
        <span className="inline-flex items-center gap-1.5">
          <Gauge className="size-3.5 opacity-60" />
          Fleet health score{" "}
          {score !== null ? (
            <span className="font-semibold text-foreground">
              {score.toFixed(2)}
            </span>
          ) : rowCounts ? (
            <span title="No bot in this fleet reported a heartbeat, so a health score cannot be measured">
              not measurable
            </span>
          ) : (
            <span title="The Gateway did not report a fleet health score">
              not reported
            </span>
          )}
        </span>
        {overview.timestamp && <span>· measured {overview.timestamp}</span>}
        {stalledNames && stalledNames.length > 0 && (
          <span className="text-destructive">
            · stalled: {stalledNames.join(", ")}
          </span>
        )}
        {overview.stalled_workers === null && (s.stalled ?? 0) > 0 && (
          <span title="The Gateway did not report the stalled-worker detail list">
            · stalled worker names not reported
          </span>
        )}
        {/* Counts the grid has no cell for. The unreadable ones are the point:
            a parsed-failed heartbeat must never disappear into a green 0. */}
        {unshownStates.length > 0 && (
          <span data-unshown-states={unshownStates.join(" · ")}>
            · also measured: {unshownStates.join(" · ")}
          </span>
        )}
        {/* The run-store reading, in words when it is absent. A bot with a run
            in flight is the one thing this strip can name rather than infer, so
            its absence has to be visible too. */}
        {workingCount !== undefined && (
          <span data-working-count={String(workingCount)}>
            · bots with a run in flight{" "}
            {typeof workingCount === "number" ? (
              <span className="font-semibold text-foreground">{workingCount}</span>
            ) : workingCount === "loading" ? (
              <span title="The run-store read has not landed yet">still reading</span>
            ) : (
              <span title={workingReason ?? "The Gateway did not report a run-store reading"}>
                not reported
              </span>
            )}
          </span>
        )}
      </div>
    </div>
  );
}
