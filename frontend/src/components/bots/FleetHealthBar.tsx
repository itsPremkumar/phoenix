"use client";

import type { FleetHealth } from "@/types/bots";
import { Bot, CheckCircle2, PauseCircle, Star, ListChecks } from "lucide-react";

export function FleetHealthBar({ health }: { health: FleetHealth }) {
  return (
    <div className="space-y-1.5">
      <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
        <div className="rounded-xl border border-border/60 bg-card px-3 py-2.5 flex items-center gap-2.5">
          <div className="size-8 rounded-lg bg-primary/10 text-primary flex items-center justify-center">
            <Bot className="size-4" />
          </div>
          <div>
            <div className="text-sm font-bold leading-none">{health.total}</div>
            <div className="text-xs text-muted-foreground mt-1">Total bots</div>
          </div>
        </div>
        <div className="rounded-xl border border-border/60 bg-card px-3 py-2.5 flex items-center gap-2.5">
          {/* Green is an all-clear claim, so it is only painted for a measured
              positive: a green "0 Active" would still read as a healthy fleet. */}
          <div
            className={`size-8 rounded-lg flex items-center justify-center ${
              health.active > 0
                ? "bg-agent-status-online/10 text-agent-status-online"
                : "bg-muted text-muted-foreground"
            }`}
          >
            <CheckCircle2 className="size-4" />
          </div>
          <div>
            <div className="text-sm font-bold leading-none">{health.active}</div>
            <div className="text-xs text-muted-foreground mt-1">Active</div>
          </div>
        </div>
        <div className="rounded-xl border border-border/60 bg-card px-3 py-2.5 flex items-center gap-2.5">
          <div className="size-8 rounded-lg bg-agent-status-paused/10 text-agent-status-paused flex items-center justify-center">
            <PauseCircle className="size-4" />
          </div>
          <div>
            <div className="text-sm font-bold leading-none">{health.paused}</div>
            <div className="text-xs text-muted-foreground mt-1">Paused</div>
          </div>
        </div>
        <div className="rounded-xl border border-border/60 bg-card px-3 py-2.5 flex items-center gap-2.5">
          <div className="size-8 rounded-lg bg-agent-status-attention/10 text-agent-status-attention flex items-center justify-center">
            <Star className="size-4" />
          </div>
          <div>
            <div className="text-sm font-bold leading-none">
              {health.avg_reputation != null ? health.avg_reputation.toFixed(2) : "unverified"}
            </div>
            <div className="text-xs text-muted-foreground mt-1">
              {health.avg_reputation != null ? "Avg reputation" : "Avg reputation — none measured"}
            </div>
          </div>
        </div>
        <div className="rounded-xl border border-border/60 bg-card px-3 py-2.5 flex items-center gap-2.5 col-span-2 sm:col-span-1">
          <div className="size-8 rounded-lg bg-secondary text-foreground flex items-center justify-center">
            <ListChecks className="size-4" />
          </div>
          <div>
            <div className="text-sm font-bold leading-none">
              {health.total_tasks != null ? health.total_tasks : "not measured"}
            </div>
            <div className="text-xs text-muted-foreground mt-1">
              {health.total_tasks != null ? "Tasks done" : "Tasks done — no counter reported"}
            </div>
          </div>
        </div>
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
