"use client";

import { Ban, ListChecks } from "lucide-react";
import {
  OpsCard,
  type ReadErrorMap,
  textOf,
  type WorkbenchConfirm,
} from "@/components/teamops/shared";
import { Badge, Btn, EmptyState, ErrorBox, SkeletonList } from "@/components/ui";
import { cancelJob, type Job, jobStatusTone } from "@/lib/teamops";

/** The Jobs subtab: durable tool tasks plus the cancelable background jobs. */
export function JobsPanel(props: {
  loading: boolean;
  readErrors: ReadErrorMap;
  load: () => Promise<void>;
  act: (fn: () => Promise<void>, ok?: string) => Promise<void>;
  mcpTasksAvailable: boolean | null;
  mcpTasks: Array<Record<string, unknown>>;
  jobs: Job[];
  setConfirm: (confirm: WorkbenchConfirm | null) => void;
}) {
  const { loading, readErrors, load, act, mcpTasks, jobs, setConfirm } = props;
  return (
    <div role="tabpanel" aria-label="Jobs" className="space-y-3 focus-visible:outline-none">
      {props.mcpTasksAvailable && (
        <div className="rounded-2xl border border-border/60 bg-card p-4">
          <p className="text-xs font-semibold mb-1.5">
            Long-running tool tasks in this chat (
            {readErrors.mcp ? "count unavailable" : mcpTasks.length})
          </p>
          {readErrors.mcp ? (
            <p className="text-xs text-muted-foreground">
              This list could not be read, so the number of tasks is unknown — it is not zero. See
              the banner above for the server&apos;s reason.
            </p>
          ) : mcpTasks.length === 0 ? (
            <p className="text-xs text-muted-foreground">None — durable tool work appears here.</p>
          ) : (
            mcpTasks.slice(0, 10).map((t) => {
              const taskId = textOf(t["task_id"]) ?? textOf(t["id"]) ?? JSON.stringify(t) ?? "";
              return (
                <p
                  key={taskId}
                  className="text-xs font-mono rounded-lg bg-muted/40 px-2.5 py-1.5 mb-1 break-all"
                >
                  {taskId.slice(0, 200)}
                </p>
              );
            })
          )}
        </div>
      )}
      <OpsCard
        id="teamops-jobs"
        title="Background jobs"
        description="Server-side jobs for long operations; cancel one to stop it."
        icon={<ListChecks className="size-4" />}
      >
        {loading ? (
          <SkeletonList rows={2} />
        ) : readErrors.jobs ? (
          <ErrorBox
            message={`Background jobs could not be read — this is a fetch failure, not an empty list. (${readErrors.jobs})`}
            onRetry={() => void load()}
          />
        ) : jobs.length === 0 ? (
          <EmptyState
            title="No background jobs"
            hint="Jobs are created by the server for long operations."
          />
        ) : (
          jobs.map((j) => (
            <div
              key={j.id || j.title}
              className="rounded-xl border border-border/60 bg-card px-4 py-2.5 flex items-center gap-2"
            >
              <div className="flex-1 min-w-0">
                <p className="text-xs font-mono truncate">
                  {j.id || "id not reported by the server"}
                </p>
                {/* The server has no `kind`: the display name is metadata.title. */}
                <p className="text-xs text-muted-foreground">
                  {j.title}
                  {j.kind ? ` · ${j.kind}` : ""}
                </p>
                {j.error && <p className="text-xs text-destructive break-words">{j.error}</p>}
              </div>
              <Badge tone={jobStatusTone(j.status)}>{j.status}</Badge>
              {/* Icon-only with neither `title` nor an accessible name: a
                screen reader announced "button" for a destructive action.
                `Btn` forwards `title` but not `aria-label`, so the name is
                carried as an `sr-only` child — which is what a screen
                reader actually reads — and the id keeps the rows
                distinguishable out of context. */}
              <Btn
                variant="danger"
                title={`Cancel background job ${j.id}`}
                onClick={() =>
                  setConfirm({
                    title: "Cancel this job?",
                    confirmLabel: "Cancel job",
                    destructive: true,
                    run: () => act(() => cancelJob(j.id), "Cancelled."),
                  })
                }
              >
                <Ban className="size-3.5" aria-hidden="true" />
                <span className="sr-only">Cancel background job {j.id}</span>
              </Btn>
            </div>
          ))
        )}
      </OpsCard>
    </div>
  );
}
