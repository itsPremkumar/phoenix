"use client";

import { RefreshCw } from "lucide-react";
import { useState } from "react";
import { Badge, Btn, EmptyState, inputCls, Notice } from "@/components/ui";
import type { WorkerFleet } from "@/lib/teamops";

/** Heartbeat-backed worker inventory; this is intentionally not labelled as
 * a socket/session registry because the Gateway does not expose that signal. */
export function WorkerFleetPanel(props: {
  fleet: WorkerFleet | null;
  error: string | null;
  onRefresh: () => void;
}) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<"all" | "dispatchable" | "stale" | "paused">("all");
  const [scrollTop, setScrollTop] = useState(0);
  const rowHeight = 66;
  const viewportHeight = 462;
  const workers = props.fleet?.workers ?? [];
  const visible = workers.filter((worker) => {
    const needle = query.trim().toLowerCase();
    const matchesQuery =
      !needle ||
      [worker.name, worker.role, worker.id].some((v) => v.toLowerCase().includes(needle));
    const matchesFilter =
      filter === "all" ||
      (filter === "dispatchable" && worker.dispatchable) ||
      (filter === "stale" && worker.liveness === "stale") ||
      (filter === "paused" && !worker.dispatchable);
    return matchesQuery && matchesFilter;
  });
  const start = Math.max(0, Math.floor(scrollTop / rowHeight) - 5);
  const end = Math.min(visible.length, Math.ceil((scrollTop + viewportHeight) / rowHeight) + 5);
  const slice = visible.slice(start, end);
  const summary = props.fleet?.summary;
  const formatCount = (value: number | null | undefined) =>
    value == null ? "—" : value.toLocaleString();
  const heartbeatText = (seconds: number | null) => {
    if (seconds == null) return "Heartbeat age unknown";
    if (seconds < 60) return `${Math.max(0, Math.floor(seconds))}s ago`;
    if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
    return `${Math.floor(seconds / 3600)}h ago`;
  };
  return (
    <div className="space-y-3">
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-2">
        {[
          ["Reported workers", formatCount(summary?.reported)],
          ["Recent heartbeat", formatCount(summary?.onlineHeartbeat)],
          ["Stale heartbeat", formatCount(summary?.staleHeartbeat)],
          ["Liveness unknown", formatCount(summary?.livenessUnknown)],
        ].map(([label, value]) => (
          <div key={label} className="rounded-xl border border-border/60 bg-card px-3 py-2.5">
            <p className="text-xs text-muted-foreground">{label}</p>
            <p className="text-lg font-semibold tabular-nums">{value}</p>
          </div>
        ))}
      </div>
      <div className="rounded-xl border border-border/60 bg-card p-3 space-y-3">
        <div className="flex flex-col md:flex-row gap-2 md:items-center">
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search worker name, role, or ID…"
            className={inputCls}
            aria-label="Search workers"
          />
          <select
            value={filter}
            onChange={(event) => setFilter(event.target.value as typeof filter)}
            className={inputCls}
            aria-label="Filter workers"
          >
            <option value="all">All reported workers</option>
            <option value="dispatchable">Dispatchable</option>
            <option value="stale">Stale heartbeat</option>
            <option value="paused">Not dispatchable</option>
          </select>
          <Btn variant="ghost" onClick={props.onRefresh}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
        </div>
        <p className="text-xs text-muted-foreground">
          Heartbeat age is the liveness signal. It does not confirm an open worker connection.
          {props.fleet?.staleAfterSeconds != null
            ? ` A heartbeat becomes stale after ${props.fleet.staleAfterSeconds}s.`
            : " The stale threshold was not reported."}
        </p>
        {summary?.truncated === true && (
          <Notice
            message={`Showing ${formatCount(summary.reported)} of a larger worker roster; the API limit is ${formatCount(summary.limit)}.`}
          />
        )}
        {props.error ? (
          <EmptyState
            title="Worker inventory unavailable"
            hint={`The API read failed: ${props.error}`}
          />
        ) : !props.fleet ? (
          <EmptyState
            title="Worker inventory not reported"
            hint="Refresh to request heartbeat-backed worker records."
          />
        ) : visible.length === 0 ? (
          <EmptyState
            title={workers.length === 0 ? "No worker records reported" : "No matching workers"}
            hint={
              workers.length === 0
                ? "Workers appear here after the Gateway has bot records."
                : "Change the search or filter to see other workers."
            }
          />
        ) : (
          <div
            className="overflow-y-auto rounded-lg border border-border/50"
            style={{ height: Math.min(viewportHeight, visible.length * rowHeight) }}
            onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
          >
            <div style={{ height: visible.length * rowHeight, position: "relative" }}>
              {slice.map((worker, index) => {
                const tone =
                  worker.liveness === "online"
                    ? "green"
                    : worker.liveness === "stale"
                      ? "amber"
                      : "gray";
                return (
                  <div
                    key={worker.id ?? worker.name}
                    className="absolute inset-x-0 flex items-center gap-3 border-b border-border/40 px-3 py-2"
                    style={{ top: (start + index) * rowHeight, height: rowHeight }}
                  >
                    <div
                      className={`size-2 shrink-0 rounded-full ${worker.liveness === "online" ? "bg-agent-status-online" : worker.liveness === "stale" ? "bg-agent-status-attention" : "bg-muted-foreground"}`}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2 min-w-0">
                        <span className="truncate text-xs font-semibold">{worker.name}</span>
                        <Badge tone={tone}>{worker.liveness} heartbeat</Badge>
                      </div>
                      <p className="truncate text-xs text-muted-foreground">
                        {worker.role} · {worker.id} · {heartbeatText(worker.secondsSinceHeartbeat)}
                      </p>
                    </div>
                    <div className="text-right shrink-0">
                      <Badge tone={worker.dispatchable ? "green" : "gray"}>
                        {worker.dispatchable ? "dispatchable" : "not dispatchable"}
                      </Badge>
                      {!worker.dispatchable && worker.pausedReason && (
                        <p
                          className="mt-1 max-w-48 truncate text-xs text-muted-foreground"
                          title={worker.pausedReason}
                        >
                          {worker.pausedReason}
                        </p>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}
        {visible.length > 0 && (
          <p className="text-xs text-muted-foreground">
            {visible.length.toLocaleString()} matching workers · rendering{" "}
            {slice.length.toLocaleString()} rows at a time
          </p>
        )}
      </div>
    </div>
  );
}
