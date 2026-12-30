// components/sections/WorkflowRunInspector.tsx — measured view of ONE workflow run.
//
// Rendered by WorkflowsSection (not a workspace view of its own), so it follows
// the ProjectCrewPanel pattern: reachable through its parent section, and the
// client contract is src/lib/workflows.ts.
//
// The honesty rules this component is built around:
//
// - A measurement that could not be taken renders as unknown, never as zero. The
//   timeline reads `timeline_source`: when the server reports "unavailable" this
//   says so instead of drawing an empty chart that looks like "everything was
//   instant".
// - Execution is never presented as acceptance. There is no "verified" badge
//   anywhere in this file, because the server sends no such claim and a
//   completed run is not a verified run.
// - A dry run is drawn as a dry run. The simulation panel always shows the
//   server's `execution_label`, so a projection can never be mistaken for work.

import { Activity, GitBranch, PauseCircle, PlayCircle, Radio, Scissors, Timer } from "lucide-react";
import { useCallback, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";

import { Badge, Btn, ErrorBox, Field, inputCls, Notice } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  type ExecutorListing,
  forkWorkflowRun,
  getExecutorReadiness,
  getRunHistory,
  getRunReport,
  getWorkflowRun,
  listWorkflowExecutors,
  type RunHistory,
  type RunReport,
  resumeWorkflowRun,
  type SimulationResult,
  signalWorkflowRun,
  simulateWorkflow,
  suspendWorkflowRun,
  sweepWorkflowWaits,
  type WorkflowRun,
} from "@/lib/workflows";

const NODE_TONES: Record<
  string,
  "green" | "amber" | "gray" | "blue" | "purple" | "cyan" | "red" | "indigo"
> = {
  succeeded: "green",
  running: "blue",
  ready: "blue",
  pending: "gray",
  waiting: "amber",
  failed: "red",
  skipped: "gray",
  cancelled: "gray",
  aborted: "red",
};

function tone(status: string) {
  return NODE_TONES[status] ?? "gray";
}

export function WorkflowRunInspector(props: {
  runId: string;
  workflowId: string;
  run: WorkflowRun | null;
  onRunChange: (run: WorkflowRun) => void;
  onNotice: (message: string) => void;
}) {
  const { runId, workflowId, run, onRunChange, onNotice } = props;
  const [report, setReport] = useState<RunReport | null>(null);
  const [history, setHistory] = useState<RunHistory | null>(null);
  const [executors, setExecutors] = useState<ExecutorListing | null>(null);
  const [simulation, setSimulation] = useState<SimulationResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [signalEvent, setSignalEvent] = useState("");
  const [signalPayload, setSignalPayload] = useState("");
  const [forked, setForked] = useState<WorkflowRun | null>(null);

  const load = useCallback(async () => {
    setError(null);
    try {
      const [r, h, e] = await Promise.all([
        getRunReport(runId),
        getRunHistory(runId),
        listWorkflowExecutors(),
      ]);
      setReport(r);
      setHistory(h);
      setExecutors(e);
    } catch (err) {
      setError(errMsg(err));
    }
  }, [runId]);

  useInitialLoad(load);

  const act = useCallback(async (key: string, fn: () => Promise<void>) => {
    setBusy(key);
    setError(null);
    try {
      await fn();
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(null);
    }
  }, []);

  const isSuspended = run?.status === "suspended";
  const canSignal = run?.status === "waiting_event";
  const domainExecutorStatus = getExecutorReadiness(executors);

  return (
    <div className="space-y-3">
      {error && <ErrorBox message={error} onRetry={() => void load()} />}

      {/* ── Run report (GET /workflows/runs/{id}/report) ────────────────── */}
      <div className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-2">
        <div className="flex items-center gap-2 flex-wrap">
          <Activity className="h-4 w-4 text-muted-foreground" />
          <span className="text-[11px] font-semibold uppercase tracking-wide">Run report</span>
          {report && (
            <Badge tone={tone(report.state)}>{report.state || "state not reported"}</Badge>
          )}
          {report && <Badge tone="gray">{report.nodes_completed} node result(s)</Badge>}
        </div>
        {!report ? (
          <p className="text-[11px] text-muted-foreground">Report not loaded.</p>
        ) : (
          <>
            <p className="text-[11px] font-mono text-muted-foreground break-all">
              {report.run_id} · {report.workflow_id || "workflow not reported"}
            </p>
            {report.error && <Notice message={`Server error: ${report.error}`} />}
            {Object.keys(report.results).length === 0 ? (
              <p className="text-[11px] text-muted-foreground">
                No node results recorded for this run yet.
              </p>
            ) : (
              <div className="flex flex-wrap gap-1.5">
                {Object.entries(report.results).map(([node, result]) => (
                  <Badge key={node} tone="gray" title={JSON.stringify(result)}>
                    {node}
                  </Badge>
                ))}
              </div>
            )}
          </>
        )}
      </div>

      {/* ── Timeline ──────────────────────────────────────────────────── */}
      <div className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-2">
        <div className="flex items-center gap-2 flex-wrap">
          <Timer className="h-4 w-4 text-muted-foreground" />
          <span className="text-[11px] font-semibold uppercase tracking-wide">Timeline</span>
          <Badge tone="amber">not supported by this route</Badge>
        </div>
        <p className="text-[11px] text-muted-foreground">
          The run report route returns only the run&apos;s state, completed-node count, results and
          error. It sends no timing, wave, critical-path, durability or provenance data, so none is
          drawn here.
        </p>
      </div>

      {/* ── Run control ───────────────────────────────────────────────── */}
      <div className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-2">
        <span className="text-[11px] font-semibold uppercase tracking-wide">Run control</span>
        <div className="flex flex-wrap gap-2">
          <Btn
            variant="ghost"
            disabled={
              busy !== null ||
              isSuspended ||
              !run ||
              run.status === "completed" ||
              run.status === "failed"
            }
            onClick={() =>
              void act("suspend", async () => {
                await suspendWorkflowRun(runId, "suspended from the Workflows inspector");
                // The route answers {id, state}, not the run: writing that
                // envelope into the runs map would blank the run's nodes and
                // states. Re-read the run instead.
                onRunChange(await getWorkflowRun(runId));
                onNotice(
                  `Run ${runId} suspended. Stepping it now returns the real status without doing work.`,
                );
                await load();
              })
            }
            title="Park the run without inventing a terminal outcome"
          >
            <PauseCircle className="h-3.5 w-3.5 mr-1" /> Suspend
          </Btn>
          <Btn
            variant="ghost"
            disabled={busy !== null || !isSuspended}
            onClick={() =>
              void act("resume", async () => {
                await resumeWorkflowRun(runId, "resumed from the Workflows inspector");
                // Same control envelope as suspend: re-read the run.
                onRunChange(await getWorkflowRun(runId));
                onNotice(`Run ${runId} resumed.`);
                await load();
              })
            }
          >
            <PlayCircle className="h-3.5 w-3.5 mr-1" /> Resume
          </Btn>
          <Btn
            variant="ghost"
            disabled={busy !== null}
            onClick={() =>
              void act("sweep", async () => {
                const next = await sweepWorkflowWaits(runId);
                // The route only counts the run's node.waiting events: it
                // fails no wait and returns no run object, so the counts are
                // reported as counts and the run is re-read instead of being
                // replaced by the empty run the count envelope would map to.
                onNotice(
                  `Sweep counted ${next.waits} external wait${
                    next.waits === 1 ? "" : "s"
                  } on run ${next.run_id || runId} (swept: ${next.swept}). No wait was failed; this route only counts waits.`,
                );
                onRunChange(await getWorkflowRun(runId));
                await load();
              })
            }
            title="Count the run's external waits (node.waiting events); this route fails none"
          >
            <Scissors className="h-3.5 w-3.5 mr-1" /> Count external waits
          </Btn>
        </div>

        {canSignal && (
          <div className="space-y-2 border-t border-border/50 pt-2">
            <Notice message="This run is parked in waiting_event. Only a matching signal will release it." />
            <div className="grid gap-2 sm:grid-cols-2">
              <Field
                label="Event name"
                hint="Must match the event_wait node's config.event exactly."
              >
                <input
                  className={inputCls}
                  value={signalEvent}
                  onChange={(e) => setSignalEvent(e.target.value)}
                  placeholder="deploy.approved"
                />
              </Field>
              <Field label="Payload (JSON)" hint="Delivered verbatim to the waiting node.">
                <input
                  className={inputCls}
                  value={signalPayload}
                  onChange={(e) => setSignalPayload(e.target.value)}
                  placeholder='{"approver":"operator"}'
                />
              </Field>
            </div>
            <Btn
              variant="primary"
              disabled={busy !== null || signalEvent.trim() === ""}
              onClick={() =>
                void act("signal", async () => {
                  let payload: unknown = null;
                  if (signalPayload.trim()) {
                    try {
                      payload = JSON.parse(signalPayload);
                    } catch {
                      throw new Error("Payload must be valid JSON, or left empty.");
                    }
                  }
                  const result = await signalWorkflowRun(runId, signalEvent.trim(), payload);
                  onNotice(
                    `Signal recorded for run ${result.run_id} (${result.signals} signal(s) on the run). ` +
                      "The route reports no match verdict; reload the run to see its state.",
                  );
                  // The signal route returns no run object: re-read the run instead
                  // of writing a fabricated one into the runs map.
                  const next = await getWorkflowRun(runId);
                  onRunChange(next);
                  await load();
                })
              }
            >
              <Radio className="h-3.5 w-3.5 mr-1" /> Send signal
            </Btn>
          </div>
        )}
      </div>

      {/* ── Fork + simulate ───────────────────────────────────────────── */}
      <div className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-2">
        <div className="flex items-center gap-2">
          <GitBranch className="h-4 w-4 text-muted-foreground" />
          <span className="text-[11px] font-semibold uppercase tracking-wide">
            Fork &amp; simulate
          </span>
        </div>

        <div className="flex flex-wrap gap-2">
          <Btn
            variant="ghost"
            disabled={busy !== null}
            onClick={() =>
              void act("fork", async () => {
                const result = await forkWorkflowRun(runId);
                setForked(result);
                onRunChange(result);
                onNotice(
                  `Forked into run ${result.run_id} (${result.status}). The source run is unchanged.`,
                );
                await load();
              })
            }
            title="Create a new run of the same workflow graph"
          >
            <GitBranch className="h-3.5 w-3.5 mr-1" /> Fork from here
          </Btn>
          <Btn
            variant="ghost"
            disabled={busy !== null}
            onClick={() =>
              void act("simulate", async () => {
                const result = await simulateWorkflow({ workflow_id: workflowId });
                setSimulation(result);
              })
            }
            title="Dry-run the workflow with no side effects"
          >
            <Scissors className="h-3.5 w-3.5 mr-1" /> Dry run
          </Btn>
        </div>

        <p className="text-[11px] text-muted-foreground">
          The fork route creates a fresh run of the same graph. It reads no fork options and
          inherits no completed work, results or state, so there is no fork point or reset choice to
          make here.
        </p>

        {forked && (
          <div className="space-y-1 text-[11px]">
            <div>
              Forked run <span className="font-mono">{forked.run_id}</span> from{" "}
              <span className="font-mono">{runId}</span> · state{" "}
              <span className="font-mono">{forked.status}</span>.
            </div>
            <div className="text-muted-foreground">
              The new run starts with an empty results map; nothing was inherited from the source
              run.
            </div>
          </div>
        )}

        {simulation && (
          <div className="space-y-1 text-[11px]">
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone="purple">{simulation.execution_label}</Badge>
              <span className="text-muted-foreground">
                {simulation.waves} wave(s) · {simulation.nodes_visited.length} node(s) reached
              </span>
            </div>
            <div className="text-muted-foreground">
              This is a projection of what the scheduler would reach. No node executed, no token was
              spent, and no acceptance is claimed.
            </div>
            <div className="flex flex-wrap gap-1.5">
              {Object.entries(simulation.node_outcomes).map(([id, status]) => (
                <Badge key={id} tone={tone(status)}>
                  {id}: {status}
                </Badge>
              ))}
            </div>
            {simulation.notes.map((n) => (
              <Notice key={n} message={n} />
            ))}
          </div>
        )}
      </div>

      {/* ── Executors ─────────────────────────────────────────────────── */}
      <div className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-1.5">
        <div className="flex items-center gap-2 flex-wrap">
          <span className="text-[11px] font-semibold uppercase tracking-wide">
            Executor readiness
          </span>
          {executors && domainExecutorStatus !== "legacy" && (
            <Badge tone={domainExecutorStatus === "all_host_bound" ? "amber" : "gray"}>
              {domainExecutorStatus === "unknown" && "Readiness unknown"}
              {domainExecutorStatus === "projection" && "Digest projection only"}
              {domainExecutorStatus === "unbound" && "No executor bound"}
              {domainExecutorStatus === "partially_host_bound" &&
                "Some domain executors host-bound"}
              {domainExecutorStatus === "all_host_bound" && "All domain executors host-bound"}
            </Badge>
          )}
        </div>
        {!executors ? (
          <p className="text-[11px] text-muted-foreground">Executor registry not reported.</p>
        ) : (
          <>
            {domainExecutorStatus === "legacy" && (
              <p className="text-[11px] text-muted-foreground">
                This Gateway does not report domain-executor readiness; execution capability is
                unknown.
              </p>
            )}
            <div className="flex flex-wrap gap-1.5">
              {executors.bound.map((name) => (
                <Badge key={name} tone={executors.domain_bound.includes(name) ? "green" : "gray"}>
                  {name}
                </Badge>
              ))}
              {executors.bound.length === 0 && (
                <span className="text-[11px] text-muted-foreground">
                  No executor is bound, so any node needing one fails honestly.
                </span>
              )}
            </div>
            {domainExecutorStatus === "projection" && (
              <p className="text-[11px] text-muted-foreground">
                The public dynamic workflow uses {executors.public_dynamic_default_executor}; it
                exercises graph mechanics only and does not perform domain work or establish
                acceptance.
              </p>
            )}
            {domainExecutorStatus === "unbound" && (
              <p className="text-[11px] text-muted-foreground">
                No executor is bound. Nodes requiring one fail honestly; no domain task is
                performed.
              </p>
            )}
            {(domainExecutorStatus === "partially_host_bound" ||
              domainExecutorStatus === "all_host_bound") && (
              <p className="text-[11px] text-muted-foreground">
                Host-bound executors can resolve matching nodes, but this status does not mean they
                ran or that work was accepted.
              </p>
            )}
            {executors.domain_binding_policy && (
              <p className="text-[11px] text-muted-foreground">
                {executors.domain_binding_policy.reason}
              </p>
            )}
            <p className="text-[11px] text-muted-foreground">{executors.note}</p>
          </>
        )}
      </div>

      {/* ── History ───────────────────────────────────────────────────── */}
      {history && history.count > 0 && (
        <details className="rounded-xl border border-border/60 bg-card/40 p-3">
          <summary className="text-[11px] font-semibold uppercase tracking-wide cursor-pointer">
            Event history ({history.count})
          </summary>
          <div className="mt-2 max-h-72 overflow-auto space-y-0.5">
            {history.events
              .slice()
              .reverse()
              .map((e) => (
                <div
                  key={`${e.index}-${e.event_id}`}
                  className="flex items-baseline gap-2 text-[11px] font-mono"
                >
                  <span className="w-10 shrink-0 text-muted-foreground tabular-nums">
                    {e.index}
                  </span>
                  <span className="w-52 shrink-0 truncate">{e.event_type}</span>
                  <span className="w-32 shrink-0 truncate text-muted-foreground">
                    {e.node_id ?? ""}
                  </span>
                  <span className="flex-1 truncate text-muted-foreground">{e.reason ?? ""}</span>
                </div>
              ))}
          </div>
        </details>
      )}
    </div>
  );
}
