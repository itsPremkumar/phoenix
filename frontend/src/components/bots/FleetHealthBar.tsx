"use client";

import type { FleetHealth } from "@/types/bots";
import { Bot, CheckCircle2, PauseCircle, Star, ListChecks } from "lucide-react";
import { StatTile } from "./StatTile";

/**
 * The roster's own counters (total / active / paused / reputation / tasks).
 *
 * Two up on a phone, three on an ordinary laptop, five only when the window
 * can give five labels their full width: the fixed five-column grid is what
 * clipped or over-wrapped the labels at 940px.
 */
export function FleetHealthBar({ health }: { health: FleetHealth }) {
  return (
    <div className="space-y-1.5">
      <div className="grid grid-cols-2 sm:grid-cols-3 xl:grid-cols-5 gap-2">
        <StatTile
          icon={<Bot className="size-4" />}
          value={health.total}
          label="Total bots"
          tone="bg-primary/10 text-primary"
        />
        {/* Green is an all-clear claim, so it is only painted for a measured
            positive: a green "0 Active" would still read as a healthy fleet. */}
        <StatTile
          icon={<CheckCircle2 className="size-4" />}
          value={health.active}
          label="Active"
          tone={
            health.active > 0
              ? "bg-agent-status-online/10 text-agent-status-online"
              : "bg-muted text-muted-foreground"
          }
        />
        <StatTile
          icon={<PauseCircle className="size-4" />}
          value={health.paused}
          label="Paused"
          tone="bg-agent-status-paused/10 text-agent-status-paused"
        />
        <StatTile
          icon={<Star className="size-4" />}
          value={health.avg_reputation != null ? health.avg_reputation.toFixed(2) : "unverified"}
          label="Avg reputation"
          title={
            health.avg_reputation != null
              ? "The average of the bots' measured reputation scores."
              : "No bot reported a reputation score, so the average is not measured."
          }
          tone="bg-agent-status-attention/10 text-agent-status-attention"
        />
        <StatTile
          icon={<ListChecks className="size-4" />}
          value={health.total_tasks != null ? health.total_tasks : "not measured"}
          label="Tasks done"
          title={
            health.total_tasks != null
              ? "Total task runs the roster reported."
              : "The roster reported no task counter, so nothing is claimed."
          }
          tone="bg-secondary text-foreground"
          className="col-span-2 sm:col-span-1"
        />
      </div>
      {/* A state the bar has no cell for is named, not dropped: total minus
          active minus paused would otherwise be an unexplained remainder. */}
      {health.disabled > 0 && (
        <p className="px-1 text-xs text-muted-foreground">
          {health.disabled} disabled · not counted as Active or Paused
        </p>
      )}
    </div>
  );
}
