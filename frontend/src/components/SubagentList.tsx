"use client";

import { Bot } from "lucide-react";
import { useEffect, useState } from "react";
import {
  type SubagentTaskListProps,
  subagentStatusView,
} from "@/components/agent-ui/subagent-status";
import { VirtualizedRows } from "@/components/VirtualizedRows";
import type { ToolTiming } from "@/lib/activity";
import { formatDuration, openTiming, settleTiming } from "@/lib/activity";
import { subscribeClock } from "@/lib/clock";
import type { SubagentTask } from "@/lib/sse-reducer";

/** One row's height before it is measured: a status line plus one meta line. */
const SUBAGENT_ROW_ESTIMATE = 44;
/** Rows kept mounted above and below the viewport while scrolling. */
const SUBAGENT_OVERSCAN = 4;

/**
 * One live row per delegated subagent, folded from `task_*` custom events.
 *
 * This is the "what is happening inside" surface: while the lead agent is
 * delegating, the transcript alone shows nothing but a spinner, so each task
 * reports its own status, latest step, step progress, and token spend as soon
 * as the run reports it.
 *
 * Everything on the row is copied from the event — status, step numbers,
 * tokens, error text. Fields the run never sent are rendered as *nothing*, not
 * as zero: an absent usage block means "not reported", never "0 tokens".
 * Durations are client-observed (see `ToolTiming`), so a task restored from
 * history shows no duration rather than an invented one.
 *
 * A swarm can delegate hundreds of tasks, so the rows are virtualized against
 * the surrounding transcript scroller: only the visible window (plus overscan)
 * is mounted, and each row is measured so multi-line rows keep their height.
 */
export function SubagentList({ tasks }: SubagentTaskListProps) {
  const [timings, setTimings] = useState<Record<string, ToolTiming>>({});
  const [now, setNow] = useState(() => Date.now());

  // Record first sighting and settlement. The `changed` guard keeps frames with
  // no subagent news from producing a new object (and therefore a re-render).
  // Folded during render (React's adjust-state pattern) rather than in an
  // effect: it only reads the `tasks` prop, and a replay of an unchanged frame
  // must not move a timestamp.
  const [timingTasks, setTimingTasks] = useState(tasks);
  if (timingTasks !== tasks) {
    setTimingTasks(tasks);
    setTimings((previous) => {
      const stamp = Date.now();
      let changed = false;
      const next = { ...previous };
      for (const task of tasks) {
        const existing = next[task.id];
        if (!existing) {
          next[task.id] = openTiming(stamp, task.status !== "running");
          changed = true;
        } else if (existing.end === undefined && task.status !== "running") {
          next[task.id] = settleTiming(existing, stamp);
          changed = true;
        }
      }
      return changed ? next : previous;
    });
  }

  const openWork = tasks.some(
    (task) =>
      task.status === "running" &&
      timings[task.id]?.end === undefined &&
      timings[task.id]?.observedRunning,
  );

  // Tick only while a duration is genuinely being measured, and then on the
  // shared heartbeat instead of a private interval: it is the same one-second
  // wall clock, and it sleeps while the window is hidden.
  useEffect(() => {
    if (!openWork) return;
    return subscribeClock(setNow);
  }, [openWork]);

  const renderRow = (task: SubagentTask) => {
    const timing = timings[task.id];
    return (
      <SubagentRow
        key={task.id}
        task={task}
        {...(timing !== undefined ? { timing } : {})}
        now={now}
      />
    );
  };

  if (tasks.length === 0) return null;
  const running = tasks.filter((task) => task.status === "running").length;

  return (
    <div className="my-2 space-y-1" data-subagent-count={tasks.length}>
      <div className="flex items-center gap-1.5 px-1 text-[11px] font-medium text-muted-foreground">
        <Bot className="size-3.5" aria-hidden="true" />
        <span>
          {tasks.length} subagent{tasks.length === 1 ? "" : "s"}
          {running > 0 ? ` · ${running} running` : ""}
        </span>
      </div>

      <VirtualizedRows
        rows={tasks}
        renderRow={renderRow}
        getItemKey={(index) => tasks[index]?.id ?? String(index)}
        estimateSize={() => SUBAGENT_ROW_ESTIMATE}
        overscan={SUBAGENT_OVERSCAN}
        marker="subagent"
      />
    </div>
  );
}

function SubagentRow({
  task,
  timing,
  now,
}: {
  task: SubagentTask;
  timing?: ToolTiming;
  now: number;
}) {
  const view = subagentStatusView(task.status);
  const Icon = view.Icon;
  const duration = formatDuration(timing, now);
  const label = task.description || "Subagent";
  const steps =
    task.messageIndex !== undefined
      ? task.totalMessages !== undefined
        ? `${task.messageIndex}/${task.totalMessages} steps`
        : `step ${task.messageIndex}`
      : null;
  const tokens = task.usage ? `${task.usage.total_tokens} tokens` : null;

  return (
    <div
      className="flex items-start gap-2 rounded-lg border border-border/60 bg-muted/30 px-2.5 py-1.5 text-xs"
      data-subagent-status={task.status}
    >
      <Icon
        className={`mt-0.5 size-3.5 shrink-0 ${view.className} ${task.status === "running" ? "animate-spin" : ""}`}
        aria-hidden="true"
      />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span
            className="min-w-0 flex-1 truncate font-medium text-foreground/90"
            title={task.description}
          >
            {label}
          </span>
          <span className={`shrink-0 text-[11px] ${view.className}`}>{view.label}</span>
          {duration && (
            <span className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
              {duration}
            </span>
          )}
        </div>

        {task.message && (
          <div className="truncate text-[11px] text-muted-foreground" title={task.message}>
            {task.message}
          </div>
        )}

        {(steps || tokens || task.error) && (
          <div className="mt-0.5 flex items-center gap-2 text-[11px] text-muted-foreground">
            {steps && <span className="shrink-0 tabular-nums">{steps}</span>}
            {tokens && <span className="shrink-0 tabular-nums">{tokens}</span>}
            {task.error && (
              <span className="min-w-0 truncate text-red-500" title={task.error}>
                {task.error}
              </span>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
