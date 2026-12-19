"use client";

import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Bot, CheckCircle2, CircleDashed, CircleSlash, Clock, XCircle } from "lucide-react";
import type { SubagentTask, SubagentTaskStatus } from "@/lib/sse-reducer";
import type { ToolTiming } from "@/lib/activity";
import { formatDuration, openTiming, settleTiming } from "@/lib/activity";
import { subscribeClock } from "@/lib/clock";

/** One row's height before it is measured: a status line plus one meta line. */
const SUBAGENT_ROW_ESTIMATE = 44;
/** Rows kept mounted above and below the viewport while scrolling. */
const SUBAGENT_OVERSCAN = 4;

/**
 * The nearest scrollable ancestor of `ref`.
 *
 * `undefined` until the first layout pass resolves it, then the element, or
 * `null` when there is none. This list lives inside a transcript scroller its
 * parent owns, so the virtualizer reads that element instead of opening a
 * second scroll region here - nested scrollers steal each other's wheel
 * events.
 */
function useScrollParent(
  ref: RefObject<HTMLElement | null>,
): HTMLElement | null | undefined {
  const [element, setElement] = useState<HTMLElement | null | undefined>(
    undefined,
  );
  useLayoutEffect(() => {
    let node = ref.current?.parentElement ?? null;
    while (node) {
      const overflowY = window.getComputedStyle(node).overflowY;
      if (
        overflowY === "auto" ||
        overflowY === "scroll" ||
        overflowY === "overlay"
      ) {
        setElement(node);
        return;
      }
      node = node.parentElement;
    }
    setElement(null);
  }, [ref]);
  return element;
}

interface SubagentListProps {
  tasks: SubagentTask[];
}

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
export function SubagentList({ tasks }: SubagentListProps) {
  const [timings, setTimings] = useState<Record<string, ToolTiming>>({});
  const [now, setNow] = useState(() => Date.now());
  const rowsRef = useRef<HTMLDivElement>(null);
  const scrollElement = useScrollParent(rowsRef);
  const [scrollMargin, setScrollMargin] = useState(0);

  const rowVirtualizer = useVirtualizer({
    count: tasks.length,
    getScrollElement: () => scrollElement ?? null,
    estimateSize: () => SUBAGENT_ROW_ESTIMATE,
    overscan: SUBAGENT_OVERSCAN,
    scrollMargin,
    getItemKey: (index) => tasks[index]?.id ?? String(index),
  });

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

  const openWork = tasks.some((task) => task.status === "running" && timings[task.id]?.end === undefined && timings[task.id]?.observedRunning);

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

  // The rows sit partway down a long transcript: their offset from the
  // scroller's top changes as messages above are added, so it is re-read after
  // every render. `scrollMargin` is what maps the virtualizer's scroller-space
  // offsets back onto this container. Deliberately no dependency list: the
  // measurement must run after every commit (the virtualizer contract), and a
  // dep list would freeze the margin at the first layout. Recorded as an
  // accepted finding in the frontend optimization plan, like ThreadSidebar's
  // identical measurement.
  useLayoutEffect(() => {
    const rows = rowsRef.current;
    if (!rows || !scrollElement) return;
    const margin =
      rows.getBoundingClientRect().top -
      scrollElement.getBoundingClientRect().top +
      scrollElement.scrollTop;
    setScrollMargin((previous) =>
      Math.abs(previous - margin) < 0.5 ? previous : margin,
    );
  });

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

      {scrollElement === null ? (
        <div ref={rowsRef}>{tasks.map(renderRow)}</div>
      ) : (
        <div
          ref={rowsRef}
          data-subagent-rows=""
          style={{
            height: `${rowVirtualizer.getTotalSize() - scrollMargin}px`,
            position: "relative",
            width: "100%",
          }}
        >
          {rowVirtualizer.getVirtualItems().map((virtualRow) => {
            const task = tasks[virtualRow.index];
            if (!task) return null;
            return (
              <div
                key={virtualRow.key}
                data-index={virtualRow.index}
                ref={rowVirtualizer.measureElement}
                className="pb-1"
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  transform: `translateY(${virtualRow.start - scrollMargin}px)`,
                }}
              >
                {renderRow(task)}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

const STATUS_VIEW: Record<SubagentTaskStatus, { label: string; className: string; Icon: typeof Bot }> = {
  running: { label: "running", className: "text-sky-500", Icon: CircleDashed },
  completed: { label: "completed", className: "text-emerald-500", Icon: CheckCircle2 },
  failed: { label: "failed", className: "text-red-500", Icon: XCircle },
  cancelled: { label: "cancelled", className: "text-muted-foreground", Icon: CircleSlash },
  timed_out: { label: "timed out", className: "text-amber-500", Icon: Clock },
};

function SubagentRow({ task, timing, now }: { task: SubagentTask; timing?: ToolTiming; now: number }) {
  const view = STATUS_VIEW[task.status];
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
    <div className="flex items-start gap-2 rounded-lg border border-border/60 bg-muted/30 px-2.5 py-1.5 text-xs" data-subagent-status={task.status}>
      <Icon className={`mt-0.5 size-3.5 shrink-0 ${view.className} ${task.status === "running" ? "animate-spin" : ""}`} aria-hidden="true" />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="min-w-0 flex-1 truncate font-medium text-foreground/90" title={task.description}>
            {label}
          </span>
          <span className={`shrink-0 text-[11px] ${view.className}`}>{view.label}</span>
          {duration && <span className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">{duration}</span>}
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
