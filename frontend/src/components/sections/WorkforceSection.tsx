"use client";

import {
  Activity,
  AlertTriangle,
  Ban,
  Check,
  CheckCircle2,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  Compass,
  Dna,
  DollarSign,
  ExternalLink,
  Eye,
  Layers,
  Play,
  Plus,
  RefreshCw,
  Repeat,
  RotateCcw,
  Save,
  Send,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Trophy,
  Zap,
} from "lucide-react";
import React, { type Dispatch, type SetStateAction, useEffect, useRef, useState } from "react";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { SearchField } from "@/components/primitives";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Badge, Btn, EmptyState, ErrorBox, Field, inputCls } from "@/components/ui";
import { optStr } from "@/lib/api-envelope";
import { errMsg } from "@/lib/http";
import { endpoints, ollamaOriginUrl } from "@/lib/phoenix/endpoints";
import { listProjects } from "@/lib/projects";
import { absoluteStamp, relTime } from "@/lib/time";
import { useAsyncRead } from "@/lib/use-async-read";
import {
  ackDM,
  benchmarkBlueprint,
  compileNextGenBlueprint,
  createCheckpoint,
  createPerpetualGoal,
  curatorCounts,
  decideApproval,
  fetchBenchmarkSuites,
  fetchBlueprints,
  fetchConsoleInsights,
  fetchCuratorReport,
  fetchInbox,
  fetchMetaLineage,
  fetchOpsAdvice,
  fetchPendingApprovals,
  fetchPerpetualStatus,
  fetchPresence,
  fetchProjectState,
  fetchSelfConfigStatus,
  fetchSkillUsage,
  fetchWarRoomData,
  type GoalAnalysisResult,
  inferSelfConfig,
  launchBlueprint,
  listCouncilCases,
  localEndpointHealth,
  type PresenceMember,
  type ProjectStateSnapshot,
  probeCanary,
  registerEpistemicClaim,
  replayTrajectory,
  reportedList,
  resolveApprovalRequest,
  restoreCheckpoint,
  runBenchmarkSuite,
  runCurator,
  sendDM,
  startPerpetualDaemon,
  stopPerpetualDaemon,
  triggerPerpetualConsolidation,
  triggerPerpetualDiscovery,
  triggerPerpetualHeartbeat,
  triggerRSICycle,
  tuneSelfConfig,
} from "@/lib/workforce";

export interface WorkforceBot {
  name: string;
  display_name: string;
}

type TabId = "warroom" | "inbox" | "presence" | "curator" | "automation" | "oversight" | "insights";

function useWorkforceProjectOptions(
  focusedProjectId: string | null,
  refreshToken: number,
  setSelectedProject: Dispatch<SetStateAction<string>>,
  clearWhenEmpty: boolean,
): {
  projects: Array<{ id: string; name: string }>;
  projectsError: string | null;
  retryProjects: () => void;
} {
  const [projects, setProjects] = useState<Array<{ id: string; name: string }>>([]);
  const [projectsError, setProjectsError] = useState<string | null>(null);
  const [projectsNonce, setProjectsNonce] = useState(0);
  const projectsReadKey = useRef("");

  useEffect(() => {
    let live = true;
    const key = `${focusedProjectId ?? ""}|${refreshToken}|${projectsNonce}`;
    projectsReadKey.current = key;
    listProjects()
      .then((rows) => {
        if (!live || projectsReadKey.current !== key) return;
        setProjects(rows.map((row) => ({ id: row.id, name: row.name })));
        const focused =
          focusedProjectId !== null && rows.some((row) => row.id === focusedProjectId);
        const firstProject = rows[0];
        if (focused) setSelectedProject(focusedProjectId);
        else if (firstProject) setSelectedProject(firstProject.id);
        else if (clearWhenEmpty) setSelectedProject("");
        setProjectsError(null);
      })
      .catch((cause) => {
        if (!live || projectsReadKey.current !== key) return;
        setProjects([]);
        setProjectsError(errMsg(cause));
      });
    return () => {
      live = false;
    };
  }, [clearWhenEmpty, focusedProjectId, projectsNonce, refreshToken, setSelectedProject]);

  return {
    projects,
    projectsError,
    retryProjects: () => setProjectsNonce((nonce) => nonce + 1),
  };
}

/** One workspace queue: its tab label and the hint shown above its panel. */
interface WorkforceQueue {
  id: TabId;
  label: string;
  hint: string;
}

/**
 * The queue roster, in the order the old tab strip rendered it.
 *
 * The hints are the panel subtitles: "cost" finds the war room, "skills" the
 * curator, "council" the oversight queue, because the thing the operator
 * remembers is often in the detail. Exported for the unit test that pins the
 * complete seven-queue set.
 */
export const QUEUES: WorkforceQueue[] = [
  {
    id: "warroom",
    label: "War Room",
    hint: "Approvals, standup, cost, contracts, presence, canary, checkpoints, lineage and daemon telemetry.",
  },
  { id: "inbox", label: "Bot Inbox", hint: "Send a direct message to a bot and read its inbox." },
  {
    id: "presence",
    label: "Presence",
    hint: "Who is on the selected project, and its canonical state snapshot.",
  },
  {
    id: "curator",
    label: "Curator",
    hint: "Skill lifecycle states and the usage telemetry feeding the curator.",
  },
  {
    id: "automation",
    label: "Automation",
    hint: "Schedule blueprints and run the evaluation suites.",
  },
  {
    id: "oversight",
    label: "Oversight",
    hint: "Pending human approvals and independent council cases.",
  },
  {
    id: "insights",
    label: "Insights",
    hint: "Week digest, autonomy advice and local endpoint health.",
  },
];

/**
 * Filter the queue roster by a trimmed, case-insensitive match on the label or
 * the hint. Exported for the unit test, which drives it directly.
 */
export function filterQueues(queues: WorkforceQueue[], query: string): WorkforceQueue[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return queues;
  return queues.filter(
    (queue) =>
      queue.label.toLowerCase().includes(needle) || queue.hint.toLowerCase().includes(needle),
  );
}

function Panel(props: {
  title: string;
  hint?: string;
  actions?: React.ReactNode;
  children: React.ReactNode;
}) {
  const titleId = React.useId();
  return (
    <section
      aria-labelledby={titleId}
      className="rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-3.5"
    >
      <div className="flex items-start justify-between gap-2 flex-wrap mb-2">
        <div>
          <h3 id={titleId} className="text-sm font-semibold tracking-tight text-agent-ink-primary">
            {props.title}
          </h3>
          {props.hint && <p className="text-xs text-agent-ink-secondary mt-0.5">{props.hint}</p>}
        </div>
        {props.actions && <div className="flex items-center gap-1.5">{props.actions}</div>}
      </div>
      {props.children}
    </section>
  );
}

/**
 * Workforce's legacy `{ data, loading, error, reload }` triple, derived
 * from the shared retaining read. The derivations preserve the old local
 * hook's lifecycle exactly: `data` is never cleared — it is the stale
 * value while a reload is in flight and the error's carried previous
 * value after a failed reload — `loading` is true in both of those
 * in-flight states, and `error` clears as soon as a re-run begins. The
 * gated tabs key off `loading` first and see no change; the war-room
 * sub-panels and the benchmark baseline read `.data` ungated and keep
 * seeing the retained value, as they did when this hook owned the state.
 */
function useAsync<T>(
  fn: () => Promise<T>,
  deps: unknown[],
): { data: T | null; loading: boolean; error: string | null; reload: () => void } {
  const { read, reload } = useAsyncRead<T>({ load: fn, deps, keepPrevious: true });
  return {
    data:
      read.state === "ok" ? read.value : read.state === "error" ? (read.previous ?? null) : null,
    loading: read.state === "loading" || (read.state === "ok" && read.stale === true),
    error: read.state === "error" ? read.reason : null,
    reload,
  };
}

function InboxTab(props: { bots: WorkforceBot[]; refreshToken: number }) {
  const [bot, setBot] = useState(props.bots[0]?.name || "");
  const [target, setTarget] = useState("");
  const [message, setMessage] = useState("");
  const [sending, setSending] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const inbox = useAsync(
    () => (bot ? fetchInbox(bot, false) : Promise.resolve({ messages: [], unread_count: 0 })),
    [bot, props.refreshToken],
  );

  const send = async () => {
    if (!bot || !target.trim() || !message.trim() || sending) return;
    setSending(true);
    setNotice(null);
    try {
      const res = (await sendDM(bot, target.trim(), message.trim())) as {
        status?: string;
        detail?: string;
      };
      if (res.status === "delivered") {
        setNotice("Delivered to inbox.");
        setMessage("");
      } else {
        setNotice(`Not delivered: ${res.detail || res.status}`);
      }
    } catch (e) {
      setNotice(errMsg(e));
    } finally {
      setSending(false);
    }
  };

  const ack = async (deliveryId: string) => {
    try {
      await ackDM(bot, deliveryId);
      inbox.reload();
    } catch (e) {
      setNotice(errMsg(e));
    }
  };

  return (
    <div className="grid gap-3 md:grid-cols-2">
      <Panel title="Send bot DM" hint="Fire-and-forget. Replies land back here.">
        <Field label="From bot">
          <select
            value={bot}
            onChange={(e) => setBot(e.target.value)}
            className={inputCls}
            aria-label="From bot"
          >
            {props.bots.map((b) => (
              <option key={b.name} value={b.name}>
                {b.display_name || b.name}
              </option>
            ))}
          </select>
        </Field>
        <Field label="To teammate">
          <input
            value={target}
            onChange={(e) => setTarget(e.target.value)}
            placeholder="researcher"
            className={inputCls}
          />
        </Field>
        <Field label="Message">
          <textarea
            value={message}
            onChange={(e) => setMessage(e.target.value)}
            rows={3}
            className={inputCls}
            placeholder="Lead with the point; include the concrete ask."
          />
        </Field>
        <Btn onClick={() => void send()} disabled={sending || !target.trim() || !message.trim()}>
          <Send className="size-3.5" /> Send DM
        </Btn>
        {notice && <p className="text-xs text-muted-foreground mt-2">{notice}</p>}
      </Panel>
      <Panel
        title={`Inbox — ${bot || "—"}`}
        hint="Newest first."
        actions={
          <Btn variant="ghost" onClick={inbox.reload}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
        }
      >
        <StateBoundary
          loading={inbox.loading}
          error={inbox.error}
          onRetry={inbox.reload}
          empty={(inbox.data?.messages.length ?? 0) === 0}
          emptyState={<EmptyState title="Inbox empty" hint="No DMs yet for this bot." />}
          skeleton={
            inbox.loading ? <p className="text-xs text-muted-foreground">Loading…</p> : null
          }
        >
          <ul className="space-y-2">
            {(inbox.data?.messages ?? []).map((m) => (
              <li key={m.delivery_id} className="rounded-xl border border-border/60 p-2.5 text-xs">
                <div className="flex items-center gap-2">
                  <strong>{m.sender}</strong>
                  <Badge tone={m.status === "unread" ? "blue" : "gray"}>{m.status}</Badge>
                  {/* DMInboxMessage.created_at is epoch seconds from
                      alpha/bots/inbox.py — parseTime handles that shape. */}
                  <time
                    dateTime={absoluteStamp(m.created_at) ?? undefined}
                    title={absoluteStamp(m.created_at) ?? undefined}
                    className="text-xs text-agent-ink-secondary tabular-nums"
                  >
                    {relTime(m.created_at) ?? "no time recorded"}
                  </time>
                  <span className="ml-auto" />
                  {m.status !== "acked" && (
                    <Btn variant="ghost" onClick={() => void ack(m.delivery_id)}>
                      Ack
                    </Btn>
                  )}
                </div>
                <p className="mt-1 whitespace-pre-wrap text-muted-foreground">{m.body}</p>
              </li>
            ))}
          </ul>
        </StateBoundary>
      </Panel>
    </div>
  );
}

const STATE_FIELDS: Array<{ key: keyof ProjectStateSnapshot; label: string }> = [
  { key: "phase", label: "phase" },
  { key: "active_tasks", label: "active tasks" },
  { key: "blocked_tasks", label: "blocked tasks" },
  { key: "completed_tasks", label: "completed tasks" },
  { key: "failed_tasks", label: "failed tasks" },
  { key: "active_agents", label: "active agents" },
  { key: "arch_version", label: "arch version" },
  { key: "open_conflicts", label: "open conflicts" },
];

function PresenceTab(props: {
  focusedProjectId: string | null;
  /** Open the selected project's full read (Projects → drill-down). */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
  refreshToken: number;
}) {
  const [projectId, setProjectId] = useState("");
  const { projects, projectsError, retryProjects } = useWorkforceProjectOptions(
    props.focusedProjectId,
    props.refreshToken,
    setProjectId,
    false,
  );
  const presence = useAsync<PresenceMember[]>(
    () => (projectId ? fetchPresence(projectId) : Promise.resolve([])),
    [projectId, props.refreshToken],
  );
  const state = useAsync<ProjectStateSnapshot | null>(
    () => (projectId ? fetchProjectState(projectId) : Promise.resolve(null)),
    [projectId, props.refreshToken],
  );

  return (
    <div className="grid gap-3 md:grid-cols-2">
      {projectsError && (
        <div className="md:col-span-2">
          <ErrorBox
            message={`Projects could not be listed — the empty picker below is not a claim that none exist. (${projectsError})`}
            onRetry={retryProjects}
          />
        </div>
      )}
      <Panel
        title="Project presence"
        hint="Who is on the project and what they hold."
        actions={
          <span className="inline-flex items-center gap-1.5">
            <select
              value={projectId}
              onChange={(e) => setProjectId(e.target.value)}
              className={inputCls}
              aria-label="Project"
            >
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
            {/* Presence lists *who* is on the project; the drill-down is where the
                rest of it (crew, runs, memory, health) is read. Offered only when a
                project is actually selected, so the control can never name a
                project that does not exist yet. */}
            {projectId && props.onOpenProjectDetails && (
              <button
                type="button"
                onClick={() => props.onOpenProjectDetails?.(projectId)}
                className="p-1.5 rounded-md text-muted-foreground hover:text-primary hover:bg-muted transition-colors cursor-pointer"
                title="Open this project's full read: staff, crew, runs, memory and health"
                aria-label="Open full project details"
              >
                <ExternalLink className="size-3.5" />
              </button>
            )}
          </span>
        }
      >
        <StateBoundary
          loading={presence.loading}
          error={presence.error}
          onRetry={presence.reload}
          empty={(presence.data?.length ?? 0) === 0}
          emptyState={
            <EmptyState title="Nobody here" hint="Join a bot to this project to staff it." />
          }
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <ul className="space-y-2">
            {(presence.data ?? []).map((m) => (
              <li key={m.bot_name} className="rounded-xl border border-border/60 p-2.5 text-xs">
                <div className="flex items-center gap-2">
                  <strong>{m.bot_name}</strong>
                  <Badge tone={m.status === "active" ? "green" : "gray"}>{m.status}</Badge>
                  <span className="text-muted-foreground">{m.role_in_project}</span>
                </div>
                {m.current_task_id && (
                  <p className="mt-1 text-muted-foreground">Task: {m.current_task_id}</p>
                )}
                {m.blocked_reason && (
                  <p className="mt-1 text-agent-status-attention">Blocked: {m.blocked_reason}</p>
                )}
              </li>
            ))}
          </ul>
        </StateBoundary>
      </Panel>
      <Panel title="Project state" hint="Canonical snapshot folded from the event bus.">
        <StateBoundary
          loading={state.loading}
          error={state.error}
          onRetry={state.reload}
          empty={!state.data}
          emptyState={<EmptyState title="No state" hint="Pick a project to inspect." />}
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <dl className="grid grid-cols-2 gap-2 text-xs">
            {STATE_FIELDS.map(({ key, label }) => (
              <div key={key} className="rounded-lg bg-muted/50 px-2.5 py-1.5">
                <dt className="text-muted-foreground">{label}</dt>
                <dd className="font-semibold">{String(state.data?.[key] ?? "—")}</dd>
              </div>
            ))}
          </dl>
        </StateBoundary>
      </Panel>
    </div>
  );
}

function CuratorTab(props: { refreshToken: number }) {
  const report = useAsync(() => fetchCuratorReport(), [props.refreshToken]);
  const usage = useAsync(() => fetchSkillUsage(), [props.refreshToken]);
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const run = async () => {
    setRunning(true);
    setResult(null);
    try {
      const counts = await runCurator();
      setResult(
        `Curator pass complete: observed ${counts.observed ?? "not reported"}, promoted ${counts.promoted ?? "not reported"}. Skill tiers were updated.`,
      );
      report.reload();
      usage.reload();
    } catch (e) {
      setResult(errMsg(e));
    } finally {
      setRunning(false);
    }
  };
  // The log is newest-first (skill_repository orders by created_at DESC), so
  // the first `run` entry is the most recent pass.
  const latestRun = report.data?.recent.find((entry) => entry.action === "run");
  const latestCounts = latestRun ? curatorCounts(latestRun.detail) : null;
  return (
    <div className="grid gap-3 md:grid-cols-2">
      <Panel
        title="Skill curator"
        hint="Stored tier rows and the most recent pass. A pass changes skill tiers; it is not a dry run."
        actions={
          <Btn
            variant="ghost"
            onClick={() => void run()}
            disabled={running}
            ariaLabel="Run curator pass: changes skill tiers"
          >
            {running ? "Running…" : "Run curator pass"}
          </Btn>
        }
      >
        <StateBoundary
          loading={report.loading}
          error={report.error}
          onRetry={report.reload}
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <div className="text-xs space-y-1.5">
            <p className="text-muted-foreground">
              {latestCounts
                ? `Latest pass: observed ${latestCounts.observed ?? "not reported"}, promoted ${latestCounts.promoted ?? "not reported"} · ${report.data?.recent.length ?? 0} log row(s)`
                : "No curator run recorded yet."}
            </p>
            {result && <p>{result}</p>}
            {(report.data?.tiers.length ?? 0) === 0 ? (
              <p className="text-muted-foreground">No skill tier rows are stored yet.</p>
            ) : (
              <ul className="space-y-1">
                {report.data?.tiers.map((tier) => (
                  <li key={tier.skill_name} className="flex items-center gap-2 flex-wrap">
                    <span className="font-mono">{tier.skill_name || "(unnamed skill)"}</span>
                    <Badge tone={curatorTierTone(tier.tier)}>
                      {tier.tier || "tier not reported"}
                    </Badge>
                    {tier.reason && <span className="text-muted-foreground">{tier.reason}</span>}
                    {tier.updated_at && (
                      <span className="ml-auto text-muted-foreground">
                        {relTime(tier.updated_at) ?? tier.updated_at}
                      </span>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </div>
        </StateBoundary>
      </Panel>
      <Panel title="Skill usage" hint="Telemetry feeding the curator.">
        <StateBoundary
          loading={usage.loading}
          error={usage.error}
          onRetry={usage.reload}
          empty={(usage.data?.length ?? 0) === 0}
          emptyState={<EmptyState title="No telemetry" hint="Use skills and counts appear here." />}
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <ul className="space-y-1 text-xs">
            {(usage.data ?? []).slice(0, 20).map((u) => (
              <li
                key={u.skill_name || u.last_used_at || "unnamed-skill"}
                className="flex items-center gap-2"
              >
                <span className="font-mono">{u.skill_name || "(unnamed skill)"}</span>
                <span className="text-muted-foreground">
                  {u.count === null ? "count not reported" : `×${u.count}`}
                </span>
                <span className="ml-auto text-muted-foreground">
                  {u.last_used_at ? (relTime(u.last_used_at) ?? u.last_used_at) : "never used"}
                </span>
              </li>
            ))}
          </ul>
        </StateBoundary>
      </Panel>
    </div>
  );
}

/** Tier tone from the stored tier name (SkillTier::as_str). */
function curatorTierTone(tier: string): "green" | "blue" | "red" | "amber" | "gray" {
  if (tier === "graduated") return "green";
  if (tier === "loadable") return "blue";
  if (tier === "candidate") return "amber";
  if (tier === "quarantined") return "red";
  return "gray";
}

function AutomationTab(props: { refreshToken: number }) {
  const blueprints = useAsync(() => fetchBlueprints(), [props.refreshToken]);
  const suites = useAsync(() => fetchBenchmarkSuites(), [props.refreshToken]);
  const [launching, setLaunching] = useState<string | null>(null);
  const [runningSuite, setRunningSuite] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const launch = async (id: string) => {
    setLaunching(id);
    try {
      const job = (await launchBlueprint(id, {})) as { job_id?: string; name?: string };
      setNotice(
        `Scheduled: ${job.name || id} (${job.job_id || "queued"}). Fill placeholders via API for custom values.`,
      );
    } catch (e) {
      setNotice(errMsg(e));
    } finally {
      setLaunching(null);
    }
  };
  const runSuite = async (name: string) => {
    setRunningSuite(name);
    try {
      const r = (await runBenchmarkSuite(name)) as {
        passed?: number;
        failed?: number;
        total?: number;
      };
      setNotice(`Suite ${name}: ${r.passed}/${r.total} passed, ${r.failed} failed.`);
    } catch (e) {
      setNotice(errMsg(e));
    } finally {
      setRunningSuite(null);
    }
  };
  return (
    <div className="grid gap-3 md:grid-cols-2">
      <Panel title="Schedule blueprints" hint="One-click recurring work.">
        <StateBoundary
          loading={blueprints.loading}
          error={blueprints.error}
          onRetry={blueprints.reload}
          empty={(blueprints.data?.length ?? 0) === 0}
          emptyState={
            <EmptyState
              title="No blueprints"
              hint="Schedulable blueprint definitions appear here."
            />
          }
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <ul className="space-y-2">
            {(
              (blueprints.data ?? []) as Array<{
                blueprint_id: string;
                title: string;
                description: string;
                cron_expression: string;
              }>
            ).map((b) => (
              <li key={b.blueprint_id} className="rounded-xl border border-border/60 p-2.5 text-xs">
                <div className="flex items-center gap-2">
                  <strong>{b.title}</strong>
                  <span className="ml-auto font-mono text-muted-foreground">
                    {b.cron_expression}
                  </span>
                  <Btn
                    variant="ghost"
                    onClick={() => void launch(b.blueprint_id)}
                    disabled={launching === b.blueprint_id}
                  >
                    {launching === b.blueprint_id ? "…" : "Schedule"}
                  </Btn>
                </div>
                <p className="mt-1 text-muted-foreground">{b.description}</p>
              </li>
            ))}
          </ul>
        </StateBoundary>
        {notice && <p className="text-xs text-muted-foreground mt-2">{notice}</p>}
      </Panel>
      <Panel title="Eval suites" hint="Deterministic nightly-grade checks, runnable now.">
        <StateBoundary
          loading={suites.loading}
          error={suites.error}
          onRetry={suites.reload}
          empty={(suites.data?.length ?? 0) === 0}
          emptyState={
            <EmptyState
              title="No eval suites"
              hint="Benchmark suites appear here when the server reports them."
            />
          }
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <ul className="space-y-2">
            {((suites.data ?? []) as Array<{ name: string; version: string; cases: number }>).map(
              (s) => (
                <li key={s.name} className="rounded-xl border border-border/60 p-2.5 text-xs">
                  <div className="flex items-center gap-2">
                    <span className="font-mono font-semibold">{s.name}</span>
                    <Badge tone="gray">
                      {s.version} · {s.cases} cases
                    </Badge>
                    <span className="ml-auto" />
                    <Btn
                      variant="ghost"
                      onClick={() => void runSuite(s.name)}
                      disabled={runningSuite === s.name}
                    >
                      {runningSuite === s.name ? "…" : "Run"}
                    </Btn>
                  </div>
                </li>
              ),
            )}
          </ul>
        </StateBoundary>
      </Panel>
    </div>
  );
}

function OversightTab(props: { refreshToken: number }) {
  const cases = useAsync(() => listCouncilCases(), [props.refreshToken]);
  const approvals = useAsync(() => fetchPendingApprovals(), [props.refreshToken]);
  const [decisionError, setDecisionError] = useState<string | null>(null);
  const decide = async (id: string, approved: boolean) => {
    setDecisionError(null);
    try {
      await decideApproval(id, approved);
    } catch (e) {
      // A failed decision is surfaced: without this the write's rejection was
      // unhandled and the operator saw nothing happen.
      setDecisionError(errMsg(e));
    } finally {
      approvals.reload();
    }
  };
  return (
    <div className="grid gap-3 md:grid-cols-2">
      <Panel
        title="Pending approvals"
        hint="Human decisions for risky actions."
        actions={
          <Btn variant="ghost" onClick={approvals.reload}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
        }
      >
        {decisionError && <ErrorBox message={decisionError} />}
        <StateBoundary
          loading={approvals.loading}
          error={approvals.error}
          onRetry={approvals.reload}
          empty={(approvals.data?.length ?? 0) === 0}
          emptyState={<EmptyState title="Nothing pending" hint="Approval requests appear here." />}
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <ul className="space-y-2">
            {(
              (approvals.data ?? []) as Array<{
                request_id: string;
                action: string;
                actor: string;
                reason: string;
              }>
            ).map((a) => (
              <li key={a.request_id} className="rounded-xl border border-border/60 p-2.5 text-xs">
                <p className="font-mono font-semibold">{a.action}</p>
                <p className="text-muted-foreground">
                  by {a.actor}
                  {a.reason ? ` — ${a.reason}` : ""}
                </p>
                <div className="mt-1.5 flex gap-1.5">
                  <Btn variant="ghost" onClick={() => void decide(a.request_id, true)}>
                    Approve
                  </Btn>
                  <Btn variant="ghost" onClick={() => void decide(a.request_id, false)}>
                    Reject
                  </Btn>
                </div>
              </li>
            ))}
          </ul>
        </StateBoundary>
      </Panel>
      <Panel
        title="Council cases"
        hint="Independent quorum over tier-1 artifacts."
        actions={
          <Btn variant="ghost" onClick={cases.reload}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
        }
      >
        <StateBoundary
          loading={cases.loading}
          error={cases.error}
          onRetry={cases.reload}
          empty={(cases.data?.length ?? 0) === 0}
          emptyState={
            <EmptyState
              title="No cases"
              hint="Open a case from the API when shipping risky artifacts."
            />
          }
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <ul className="space-y-2">
            {(
              (cases.data ?? []) as Array<{ case_id: string; artifact_id: string; status: string }>
            ).map((c) => (
              <li
                key={c.case_id}
                className="flex items-center gap-2 rounded-xl border border-border/60 p-2.5 text-xs"
              >
                <span className="font-mono">{c.case_id}</span>
                <span className="text-muted-foreground truncate">{c.artifact_id}</span>
                <span className="ml-auto" />
                <Badge
                  tone={c.status === "ship" ? "green" : c.status === "hold" ? "amber" : "gray"}
                >
                  {c.status}
                </Badge>
              </li>
            ))}
          </ul>
        </StateBoundary>
      </Panel>
    </div>
  );
}

function InsightsTab(props: { refreshToken: number }) {
  const digest = useAsync(() => fetchConsoleInsights(7), [props.refreshToken]);
  const advice = useAsync(() => fetchOpsAdvice(1), [props.refreshToken]);
  const health = useAsync(() => localEndpointHealth(ollamaOriginUrl()), [props.refreshToken]);
  return (
    <div className="grid gap-3 md:grid-cols-2">
      <Panel title="Week digest" hint="Runs, models, activity, top skills.">
        <StateBoundary
          loading={digest.loading}
          error={digest.error}
          onRetry={digest.reload}
          empty={!digest.data?.digest}
          emptyState={<p className="text-xs text-muted-foreground">No activity.</p>}
          skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
        >
          <pre className="whitespace-pre-wrap text-xs text-muted-foreground">
            {digest.data?.digest}
          </pre>
        </StateBoundary>
      </Panel>
      <div className="grid gap-3">
        <Panel title="Autonomy advice" hint="What the resource monitor recommends.">
          <StateBoundary
            loading={advice.loading}
            error={advice.error}
            onRetry={advice.reload}
            empty={(advice.data?.length ?? 0) === 0}
            emptyState={
              <p className="text-xs text-muted-foreground">No autonomy advice reported.</p>
            }
            skeleton={<p className="text-xs text-muted-foreground">Loading…</p>}
          >
            {advice.data && (
              <div className="text-xs space-y-1">
                {advice.data.map((row) => (
                  <p
                    key={`${row.severity ?? ""}-${row.advice ?? ""}`}
                    className="flex items-start gap-1.5"
                  >
                    <Badge
                      tone={
                        row.severity === "error" || row.severity === "critical"
                          ? "red"
                          : row.severity === "warning"
                            ? "amber"
                            : "blue"
                      }
                    >
                      {row.severity ?? "severity not reported"}
                    </Badge>
                    <span className="text-muted-foreground">
                      {row.advice ?? "advice text not reported"}
                    </span>
                  </p>
                ))}
              </div>
            )}
          </StateBoundary>
        </Panel>
        <Panel title="Local endpoint" hint="Ollama default probe.">
          <StateBoundary
            loading={health.loading}
            error={health.error}
            onRetry={health.reload}
            empty={!health.data}
            emptyState={
              <p className="text-xs text-muted-foreground">No endpoint health reported.</p>
            }
            skeleton={<p className="text-xs text-muted-foreground">Probing…</p>}
          >
            {health.data && (
              <p className="text-xs">
                <Badge tone={health.data.reachable ? "green" : "gray"}>
                  {health.data.reachable ? "reachable" : "offline"}
                </Badge>{" "}
                {health.data.reachable
                  ? `${health.data.models.length} model(s): ${health.data.models.slice(0, 5).join(", ")}`
                  : health.data.reason}
              </p>
            )}
          </StateBoundary>
        </Panel>
      </div>
    </div>
  );
}

function WarRoomTab(props: {
  focusedProjectId: string | null;
  /** Open the selected project's full read (Projects → drill-down). */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
  refreshToken: number;
}) {
  /* Empty means "no project chosen", and it is deliberately **not** the literal
     * "default"*.

       The old initial value was `"default"`, and the picker rendered an
       `<option value="default">default</option>` whenever the project list came
       back empty. On an installation with no projects that invented a project
       that cannot exist, then four `useAsync` reads fired against it on mount —
       `/projects/default/war-room`, `/self-config/status`, `/meta-compiler/lineage`
       and `/perpetual/status` all 404 — so the tab rendered four failure states
       instead of saying there is nothing to inspect. Measured on an install with
       zero projects; every one of those 404s appeared in the UI audit.

       The reads below are gated on a non-empty id, and an empty list now renders
       as an honest absence rather than a selectable fiction. */
  const [selectedProject, setSelectedProject] = useState<string>("");
  const { projects, projectsError, retryProjects } = useWorkforceProjectOptions(
    props.focusedProjectId,
    props.refreshToken,
    setSelectedProject,
    true,
  );
  const [approvalBusy, setApprovalBusy] = useState<Record<string, boolean>>({});
  const [approvalNotice, setApprovalNotice] = useState<string | null>(null);
  const [expandedSpecKey, setExpandedSpecKey] = useState<string | null>(null);
  const [expandedContractId, setExpandedContractId] = useState<string | null>(null);
  const [checkpointTag, setCheckpointTag] = useState<string>("v1.0.0-snapshot");
  const [checkpointBusy, setCheckpointBusy] = useState<boolean>(false);
  const [pendingRestore, setPendingRestore] = useState<string | null>(null);
  const [canaryBusy, setCanaryBusy] = useState<boolean>(false);
  const inferGoalInputId = React.useId();
  const tuneBudgetId = React.useId();
  const tuneCompactionId = React.useId();
  const newGoalTitleId = React.useId();

  const warRoom = useAsync(
    () => (selectedProject ? fetchWarRoomData(selectedProject) : Promise.resolve(null)),
    [selectedProject, props.refreshToken],
  );

  const handleApproval = async (requestId: string, approved: boolean) => {
    setApprovalBusy((prev) => ({ ...prev, [requestId]: true }));
    setApprovalNotice(null);
    try {
      await resolveApprovalRequest(selectedProject, requestId, approved);
      setApprovalNotice(
        approved ? `Approved request ${requestId}` : `Rejected request ${requestId}`,
      );
      warRoom.reload();
    } catch (e) {
      setApprovalNotice(`Failed to resolve request: ${errMsg(e)}`);
    } finally {
      setApprovalBusy((prev) => ({ ...prev, [requestId]: false }));
    }
  };

  const handleCreateCheckpoint = async () => {
    if (!checkpointTag.trim() || checkpointBusy) return;
    setCheckpointBusy(true);
    try {
      const res = await createCheckpoint(selectedProject, checkpointTag.trim());
      setApprovalNotice(`Snapshot created: ${res.checkpoint_id} (${res.tag})`);
      warRoom.reload();
    } catch (e) {
      setApprovalNotice(`Failed to create checkpoint: ${errMsg(e)}`);
    } finally {
      setCheckpointBusy(false);
    }
  };

  const handleRestoreCheckpoint = async (checkpointId: string) => {
    setCheckpointBusy(true);
    try {
      await restoreCheckpoint(selectedProject, checkpointId);
      setApprovalNotice(`Restored workspace state from checkpoint: ${checkpointId}`);
      warRoom.reload();
    } catch (e) {
      setApprovalNotice(`Failed to restore checkpoint: ${errMsg(e)}`);
      // Rethrow so ConfirmDialog keeps itself open and shows the reason inline;
      // a dismissed dialog over a failed restore would read as success.
      throw e;
    } finally {
      setCheckpointBusy(false);
    }
  };

  const handleProbeCanary = async () => {
    setCanaryBusy(true);
    try {
      const res = await probeCanary(selectedProject, endpoints.dev_ui, false);
      setApprovalNotice(
        `Canary probe completed: ${res.status.toUpperCase()} (Latency: ${res.latency_ms}ms)`,
      );
      warRoom.reload();
    } catch (e) {
      setApprovalNotice(`Failed to run canary probe: ${errMsg(e)}`);
    } finally {
      setCanaryBusy(false);
    }
  };

  const pendingApprovals = warRoom.data?.pending_approvals || [];
  const contracts = warRoom.data?.contracts || [];
  const costSummary = warRoom.data?.cost_summary;
  const livingSpec = warRoom.data?.living_spec;
  const standup = warRoom.data?.standup;
  const checkpoints = warRoom.data?.checkpoints || [];
  const leaderboard = warRoom.data?.leaderboard || [];
  const canaryHistory = warRoom.data?.canary_history || [];
  const visualQa = warRoom.data?.visual_qa || [];
  const avoLineage = warRoom.data?.avo_lineage;
  const epistemicClaims = warRoom.data?.epistemic_claims || [];
  const rsiStatus = warRoom.data?.rsi_status;
  const trajectories = warRoom.data?.trajectories || [];

  const [avoBusy, setAvoBusy] = useState(false);
  const [rsiBusy, setRsiBusy] = useState(false);
  const [claimText, setClaimText] = useState("");
  const [activeGoalId, setActiveGoalId] = useState<string>("");

  const handleTriggerAVO = async () => {
    if (avoBusy) return;
    setAvoBusy(true);
    try {
      // Fail closed: POST /projects/{id}/avo/iterate requires measured
      // correctness, performance_score and quality_score — the server no
      // longer substitutes defaults (it used to commit versions scored
      // 0.88/0.92 without any real evaluation). This UI has no real
      // measurement source, so we neither post invented scores nor ask the
      // server to invent them: nothing is committed until a real
      // evaluation supplies measurements.
      setApprovalNotice(
        "AVO iteration not started: measured correctness/performance/quality scores are required and none are available client-side. No version was committed.",
      );
    } finally {
      setAvoBusy(false);
    }
  };

  const handleTriggerRSI = async () => {
    if (rsiBusy) return;
    setRsiBusy(true);
    try {
      const res = (await triggerRSICycle(selectedProject, {
        bottleneck: "Context window saturation during long-running tasks",
        target_component: "compaction",
      })) as { stage?: string };
      setApprovalNotice(
        `RSI preview response: ${res.stage || "received"}. Synthetic evidence does not establish promotion, rollback, or regression safety.`,
      );
      warRoom.reload();
    } catch (e) {
      setApprovalNotice(`RSI error: ${errMsg(e)}`);
    } finally {
      setRsiBusy(false);
    }
  };

  const handleAddClaim = async () => {
    if (!claimText.trim()) return;
    try {
      await registerEpistemicClaim(selectedProject, {
        text: claimText.trim(),
        status: "hypothesis",
        // No invented prior confidence: the backend applies its neutral 0.5
        // baseline for an untested hypothesis instead of the frontend seeding
        // a plausible-looking fabricated number (was 0.6).
        falsification_test: "Automated verification suite",
      });
      setClaimText("");
      setApprovalNotice("Epistemic claim registered.");
      warRoom.reload();
    } catch (e) {
      setApprovalNotice(`Claim registration error: ${errMsg(e)}`);
    }
  };

  const handleReplayTrajectory = async (goalId: string, stepIndex: number) => {
    try {
      await replayTrajectory(selectedProject, goalId, stepIndex);
      setApprovalNotice(`Time-travel trajectory replay simulated forward from step #${stepIndex}.`);
    } catch (e) {
      setApprovalNotice(`Trajectory replay error: ${errMsg(e)}`);
    }
  };

  // Feature 1: Autonomous Self-Configuration Engine
  const selfConfig = useAsync(
    () => (selectedProject ? fetchSelfConfigStatus(selectedProject) : Promise.resolve(null)),
    [selectedProject, props.refreshToken],
  );
  const [inferGoalInput, setInferGoalInput] = useState(
    "Build a self-configuring ASI harness with autonomous replication and continuous healing",
  );
  const [inferringConfig, setInferringConfig] = useState(false);
  const [lastAnalysis, setLastAnalysis] = useState<GoalAnalysisResult | null>(null);
  const [tuneBudget, setTuneBudget] = useState<number>(8192);
  const [tuneCompaction, setTuneCompaction] = useState<number>(50000);
  const [tuneBusy, setTuneBusy] = useState(false);

  // Feature 2: Recursive Agent Meta-Compiler
  const metaLineage = useAsync(
    () => (selectedProject ? fetchMetaLineage(selectedProject) : Promise.resolve(null)),
    [selectedProject, props.refreshToken],
  );
  const [optimTarget] = useState("performance_and_reasoning");
  const [compilingGen, setCompilingGen] = useState(false);
  const [benchmarkingBp, setBenchmarkingBp] = useState<string | null>(null);

  // Feature 3: Perpetual Never-Ending Daemon
  const perpetualStatus = useAsync(
    () => (selectedProject ? fetchPerpetualStatus(selectedProject) : Promise.resolve(null)),
    [selectedProject, props.refreshToken],
  );
  const [perpetualBusy, setPerpetualBusy] = useState(false);
  const [newGoalTitle, setNewGoalTitle] = useState("");

  const handleInferConfig = async () => {
    if (!inferGoalInput.trim() || inferringConfig) return;
    setInferringConfig(true);
    try {
      const res = await inferSelfConfig(selectedProject, inferGoalInput.trim());
      setLastAnalysis(res.analysis);
      setApprovalNotice(
        `Auto-configuration inferred: ${res.analysis.domain.toUpperCase()} domain, ${res.analysis.suggested_mode.toUpperCase()} mode.`,
      );
      selfConfig.reload();
    } catch (e) {
      setApprovalNotice(`Self-config error: ${errMsg(e)}`);
    } finally {
      setInferringConfig(false);
    }
  };

  const handleTuneConfig = async () => {
    setTuneBusy(true);
    try {
      await tuneSelfConfig(selectedProject, {
        reasoning_budget_tokens: Number(tuneBudget),
        context_compaction_threshold: Number(tuneCompaction),
      });
      setApprovalNotice(
        `Dynamic parameters tuned: budget=${tuneBudget} tokens, compaction=${tuneCompaction} chars.`,
      );
      selfConfig.reload();
    } catch (e) {
      setApprovalNotice(`Tuning error: ${errMsg(e)}`);
    } finally {
      setTuneBusy(false);
    }
  };

  const handleCompileNextGen = async () => {
    setCompilingGen(true);
    try {
      const res = await compileNextGenBlueprint(selectedProject, {
        optimization_target: optimTarget,
      });
      setApprovalNotice(
        `Meta-Compiler synthesized: ${res.name} (Gen ${res.generation}, Strategy: ${res.reasoning_strategy})`,
      );
      metaLineage.reload();
    } catch (e) {
      setApprovalNotice(`Compile error: ${errMsg(e)}`);
    } finally {
      setCompilingGen(false);
    }
  };

  const handleSynthesizeSpecialist = async (domain: string) => {
    setCompilingGen(true);
    try {
      const res = await compileNextGenBlueprint(selectedProject, {
        specialist_domain: domain,
      });
      setApprovalNotice(`Specialist synthesized: ${res.name} for ${domain}`);
      metaLineage.reload();
    } catch (e) {
      setApprovalNotice(`Specialist error: ${errMsg(e)}`);
    } finally {
      setCompilingGen(false);
    }
  };

  const handleBenchmark = async (bpId: string) => {
    setBenchmarkingBp(bpId);
    try {
      // The regression baseline must be stated by the caller; the server no
      // longer defaults baseline_score. Use the active head's recorded
      // scorecard ("match or improve current") and fail closed when no real
      // scorecard exists instead of inventing a threshold client-side.
      const baseline = metaLineage.data?.active_scorecard?.composite_score;
      if (typeof baseline !== "number" || !Number.isFinite(baseline) || baseline <= 0) {
        setApprovalNotice(
          "Benchmark not started: no active scorecard is available to set the regression baseline (baseline_score is required and never defaulted).",
        );
        return;
      }
      const res = await benchmarkBlueprint(selectedProject, bpId, baseline);
      setApprovalNotice(
        `Synthetic benchmark preview: score=${res.composite_score}. Not measured regression evidence or release authorization.`,
      );
      metaLineage.reload();
    } catch (e) {
      setApprovalNotice(`Benchmark error: ${errMsg(e)}`);
    } finally {
      setBenchmarkingBp(null);
    }
  };

  const handleToggleDaemon = async (running: boolean) => {
    setPerpetualBusy(true);
    try {
      const res = running
        ? await stopPerpetualDaemon(selectedProject)
        : await startPerpetualDaemon(selectedProject);
      setApprovalNotice(
        `Daemon preview response: ${res.state}. Durable background execution is not verified.`,
      );
      perpetualStatus.reload();
    } catch (e) {
      setApprovalNotice(`Daemon control error: ${errMsg(e)}`);
    } finally {
      setPerpetualBusy(false);
    }
  };

  const handleHeartbeat = async () => {
    setPerpetualBusy(true);
    try {
      const res = await triggerPerpetualHeartbeat(selectedProject);
      setApprovalNotice(
        `Heartbeat #${optStr(res["heartbeat"], { coerce: true, fallback: "" }) || "?"} pulsed: State=${optStr(res["state"], { coerce: true, fallback: "" }) || "not reported"}, Progress=${optStr(res["goal_progress_percent"], { coerce: true, fallback: "" }) || "not reported"}%`,
      );
      perpetualStatus.reload();
    } catch (e) {
      setApprovalNotice(`Heartbeat error: ${errMsg(e)}`);
    } finally {
      setPerpetualBusy(false);
    }
  };

  const handleDiscover = async () => {
    setPerpetualBusy(true);
    try {
      const res = await triggerPerpetualDiscovery(selectedProject);
      setApprovalNotice(
        `Task discovery preview: ${res.discovered_count} candidate tasks returned; execution is not verified.`,
      );
      perpetualStatus.reload();
    } catch (e) {
      setApprovalNotice(`Discovery error: ${errMsg(e)}`);
    } finally {
      setPerpetualBusy(false);
    }
  };

  const handleConsolidate = async () => {
    setPerpetualBusy(true);
    try {
      const res = (await triggerPerpetualConsolidation(selectedProject)) as { summary?: string };
      setApprovalNotice(
        `Memory consolidation preview: ${res.summary || "No summary returned"}. Runtime changes are not verified.`,
      );
      perpetualStatus.reload();
    } catch (e) {
      setApprovalNotice(`Consolidation error: ${errMsg(e)}`);
    } finally {
      setPerpetualBusy(false);
    }
  };

  const handleCreateGoal = async () => {
    if (!newGoalTitle.trim()) return;
    try {
      await createPerpetualGoal(selectedProject, newGoalTitle.trim());
      setNewGoalTitle("");
      setApprovalNotice("New perpetual goal queued for continuous pursuit.");
      perpetualStatus.reload();
    } catch (e) {
      setApprovalNotice(`Create goal error: ${errMsg(e)}`);
    }
  };

  // The war-room route may omit these lists entirely (it does today). Keep
  // "not reported" separate from a measured empty list so the panels cannot
  // claim zero members/locks/events the Gateway never measured.
  const memberList = reportedList(warRoom.data?.members);
  const lockList = reportedList(warRoom.data?.active_locks);
  const eventList = reportedList(warRoom.data?.events);
  const paretoFrontier = reportedList(metaLineage.data?.pareto_frontier);

  return (
    <div className="space-y-3">
      {projectsError && (
        <ErrorBox
          message={`Projects could not be listed — the picker below may be empty because the read failed, not because none exist. (${projectsError})`}
          onRetry={retryProjects}
        />
      )}
      <SettingsCard title="War Room scope" description="The project this telemetry is read from.">
        <SettingsRow
          label="Project Workspace"
          description="Reads stay dormant until a real project is selected."
        >
          <div className="flex items-center gap-1.5 flex-wrap justify-end">
            {/* `aria-label` rather than `htmlFor`/`id`: the visible label is not
                programmatically associated without them, so a screen reader
                announced this as an unlabelled combo box. */}
            <select
              aria-label="Project workspace"
              value={selectedProject}
              onChange={(e) => setSelectedProject(e.target.value)}
              className="text-xs bg-muted/50 border border-border/60 rounded-lg px-2.5 py-1"
            >
              {/* The honest absence. This used to be
                  `<option value="default">default</option>` — a project offered to
                  the user that the server has never heard of, whose every read 404s.
                  A disabled option cannot be chosen, so it cannot be a control that
                  looks actionable and cannot succeed. */}
              {projects.length === 0 && (
                <option value="" disabled>
                  {projectsError ? "Projects could not be listed" : "No projects exist yet"}
                </option>
              )}
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} ({p.id})
                </option>
              ))}
            </select>
            {/* The war room shows telemetry *about* this project; the drill-down
                is the rest of the read, and the picker defaults to whichever
                project was focused — so this is the one control that can move
                from "watching" to "reading" without a trip through the list. */}
            {selectedProject && props.onOpenProjectDetails && (
              <button
                type="button"
                onClick={() => props.onOpenProjectDetails?.(selectedProject)}
                className="p-1.5 rounded-md text-muted-foreground hover:text-primary hover:bg-muted transition-colors cursor-pointer"
                title="Open this project's full read: staff, crew, runs, memory and health"
                aria-label="Open full project details"
              >
                <ExternalLink className="size-3.5" />
              </button>
            )}
            <Btn variant="ghost" onClick={() => warRoom.reload()}>
              <RefreshCw className="size-3 mr-1" /> Refresh Telemetry
            </Btn>
          </div>
        </SettingsRow>
      </SettingsCard>

      {approvalNotice && (
        <div className="text-xs p-2.5 rounded-xl border border-primary/30 bg-primary/10 text-primary flex items-center justify-between">
          <span>{approvalNotice}</span>
          <button
            type="button"
            onClick={() => setApprovalNotice(null)}
            className="text-xs underline ml-2"
          >
            Dismiss
          </button>
        </div>
      )}

      <StateBoundary
        loading={warRoom.loading}
        error={warRoom.error}
        onRetry={warRoom.reload}
        skeleton={
          <p className="text-xs text-muted-foreground">Connecting to War Room telemetry...</p>
        }
      >
        {warRoom.data ? (
          <div className="space-y-3">
            {/* Top: Emergency Status Bar */}
            <div className="flex items-center justify-between p-3 rounded-xl border border-border/60 bg-muted/20">
              <div className="flex items-center gap-2">
                <span
                  className={`size-2.5 rounded-full ${warRoom.data.kill_switch?.active ? "bg-agent-status-error animate-ping" : warRoom.data.kill_switch ? "bg-agent-status-online" : "bg-muted-foreground/50"}`}
                />
                <span className="text-xs font-bold">
                  {warRoom.data.kill_switch?.active
                    ? "EMERGENCY STOP ENGAGED"
                    : warRoom.data.kill_switch
                      ? "Autonomous Workforce Active"
                      : "Kill switch not reported"}
                </span>
                {warRoom.data.kill_switch?.reason && (
                  <span className="text-xs text-muted-foreground">
                    ({warRoom.data.kill_switch.reason})
                  </span>
                )}
              </div>
              <div className="flex items-center gap-2">
                {pendingApprovals.length > 0 && (
                  <Badge tone="amber">{pendingApprovals.length} Approval Pending</Badge>
                )}
                <Badge
                  tone={
                    warRoom.data.kill_switch?.active
                      ? "amber"
                      : memberList.reported
                        ? "green"
                        : "gray"
                  }
                >
                  {memberList.reported
                    ? `${memberList.items.length} Active Bot(s)`
                    : "Active bots not reported"}
                </Badge>
              </div>
            </div>

            <h2 className="pt-1 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
              Approvals &amp; operations
            </h2>
            {/* 1. Human-in-the-Loop Approval Queue */}
            <Panel
              title={`Human Approval Queue (${pendingApprovals.length})`}
              hint="Review and authorize high-risk actions (code merge, production push, schema migration)"
              actions={
                <Badge tone={pendingApprovals.length > 0 ? "amber" : "green"}>
                  {pendingApprovals.length > 0 ? "Action Required" : "All Clear"}
                </Badge>
              }
            >
              {pendingApprovals.length === 0 ? (
                <p className="text-xs text-muted-foreground py-2">
                  No pending approval requests. Operations are proceeding within autonomous
                  boundaries.
                </p>
              ) : (
                <div className="space-y-2.5">
                  {pendingApprovals.map((req) => (
                    <div
                      key={req.request_id}
                      className="rounded-xl border border-agent-status-attention/30 bg-agent-status-attention/5 p-3 space-y-2 text-xs"
                    >
                      <div className="flex items-center justify-between flex-wrap gap-2">
                        <div className="flex items-center gap-2">
                          <ShieldAlert className="size-4 text-agent-status-attention shrink-0" />
                          <span className="font-semibold text-foreground">@{req.bot_name}</span>
                          <span className="text-muted-foreground font-mono">
                            [{req.action_type}]
                          </span>
                          <span
                            className={`text-xs uppercase font-bold px-1.5 py-0.5 rounded ${
                              req.risk_level === "critical"
                                ? "bg-agent-status-error/20 text-agent-status-error"
                                : req.risk_level === "high"
                                  ? "bg-agent-status-attention/20 text-agent-status-attention"
                                  : "bg-agent-status-busy/15 text-agent-status-busy"
                            }`}
                          >
                            {req.risk_level} risk
                          </span>
                        </div>
                        <div className="flex items-center gap-1.5">
                          <Btn
                            variant="primary"
                            disabled={approvalBusy[req.request_id]}
                            onClick={() => void handleApproval(req.request_id, true)}
                          >
                            <Check className="size-3" /> Approve
                          </Btn>
                          <Btn
                            variant="danger"
                            disabled={approvalBusy[req.request_id]}
                            onClick={() => void handleApproval(req.request_id, false)}
                          >
                            <Ban className="size-3" /> Reject
                          </Btn>
                        </div>
                      </div>

                      {req.diff_preview && (
                        <div className="rounded-lg border border-border/60 bg-muted/30 p-2 font-mono text-xs overflow-x-auto whitespace-pre">
                          {req.diff_preview}
                        </div>
                      )}

                      {req.details && Object.keys(req.details).length > 0 && (
                        <div className="text-xs text-muted-foreground font-mono bg-background/50 p-2 rounded border border-border/40">
                          {JSON.stringify(req.details, null, 2)}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </Panel>

            {/* 2. Standup & Blocker Alerts */}
            {standup && (
              <Panel
                title="Autonomous Standup Briefing"
                hint={`Executive sync across active agents • ${standup.timestamp ? new Date(standup.timestamp).toLocaleTimeString() : "Live"}`}
              >
                <div className="space-y-2 text-xs">
                  <p className="text-foreground leading-relaxed bg-muted/30 p-2.5 rounded-xl border border-border/60">
                    {standup.executive_summary || "Workforce is progressing according to schedule."}
                  </p>

                  {standup.blockers && standup.blockers.length > 0 && (
                    <div className="rounded-xl border border-agent-status-attention/30 bg-agent-status-attention/5 p-2.5 space-y-1">
                      <div className="flex items-center gap-1.5 font-semibold text-agent-status-attention text-xs">
                        <AlertTriangle className="size-3.5" />
                        <span>Critical Path Blockers ({standup.blockers.length})</span>
                      </div>
                      <ul className="list-disc list-inside space-y-0.5 text-muted-foreground text-xs">
                        {standup.blockers.map((b) => (
                          <li key={b}>{b}</li>
                        ))}
                      </ul>
                    </div>
                  )}

                  {standup.stagnant_alerts && standup.stagnant_alerts.length > 0 && (
                    <div className="space-y-1.5">
                      <span className="text-xs font-semibold text-muted-foreground">
                        Stagnation & Bottleneck Alerts:
                      </span>
                      {standup.stagnant_alerts.map((stg) => (
                        <div
                          key={stg.task_id}
                          className="flex items-center justify-between p-2 rounded-lg bg-muted/40 text-xs border border-border/50"
                        >
                          <div>
                            <span className="font-mono font-semibold text-primary">
                              {stg.task_id}
                            </span>
                            <span className="text-muted-foreground ml-1.5">
                              by @{stg.assignee_bot} ({stg.minutes_inactive}m inactive)
                            </span>
                            <p className="text-xs text-muted-foreground mt-0.5">
                              {stg.recommendation}
                            </p>
                          </div>
                          <Badge tone="amber">Stalled</Badge>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </Panel>
            )}

            {/* 3. Cost Governor & Token Burn-Rate */}
            {costSummary && (
              <Panel
                title="Token Burn-Rate & Financial Governance"
                hint="Real-time spend tracking and model tier throttling against daily budget"
              >
                <div className="space-y-3 text-xs">
                  <div className="flex items-center justify-between">
                    <div className="flex items-center gap-2">
                      <DollarSign className="size-4 text-agent-status-online" />
                      <span className="font-bold text-foreground">
                        ${costSummary.current_spend_24h.toFixed(2)} / $
                        {costSummary.daily_budget_usd.toFixed(2)} USD (24h)
                      </span>
                    </div>
                    <Badge tone={costSummary.budget_utilized_ratio > 0.9 ? "amber" : "green"}>
                      {(costSummary.budget_utilized_ratio * 100).toFixed(1)}% consumed
                    </Badge>
                  </div>

                  <div className="w-full bg-muted rounded-full h-2 overflow-hidden border border-border/60">
                    <div
                      className={`h-full transition-all rounded-full ${
                        costSummary.budget_utilized_ratio > 0.9
                          ? "bg-agent-status-error"
                          : costSummary.budget_utilized_ratio > 0.7
                            ? "bg-agent-status-attention"
                            : "bg-agent-status-online"
                      }`}
                      style={{
                        width: `${Math.min(100, Math.max(0, costSummary.budget_utilized_ratio * 100))}%`,
                      }}
                    />
                  </div>

                  {costSummary.bot_breakdown &&
                    Object.keys(costSummary.bot_breakdown).length > 0 && (
                      <div className="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-2 pt-1">
                        {Object.entries(costSummary.bot_breakdown).map(([bname, bdata]) => (
                          <div
                            key={bname}
                            className="p-2 rounded-lg bg-muted/30 border border-border/50 text-xs font-mono"
                          >
                            <div className="flex items-center justify-between font-semibold text-foreground mb-0.5">
                              <span>@{bname}</span>
                              <span className="text-agent-status-online font-sans">
                                ${bdata.cost_usd.toFixed(3)}
                              </span>
                            </div>
                            <div className="text-xs text-muted-foreground">
                              {bdata.input_tokens.toLocaleString()} in /{" "}
                              {bdata.output_tokens.toLocaleString()} out
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                </div>
              </Panel>
            )}

            {/* 4. Definition of Done & Task Contracts */}
            <Panel
              title={`Task Contracts & Definition of Done (${contracts.length})`}
              hint="Enforced quality gates with verifiable evidence receipts (test suites, diff hashes)"
            >
              {contracts.length === 0 ? (
                <p className="text-xs text-muted-foreground py-1">
                  No formal task contracts established yet for this workspace.
                </p>
              ) : (
                <div className="space-y-2">
                  {contracts.map((c) => {
                    const isExpanded = expandedContractId === c.task_id;
                    return (
                      <div
                        key={c.task_id}
                        className="rounded-xl border border-border/60 bg-muted/20 p-2.5 text-xs space-y-1.5"
                      >
                        <div className="flex items-center justify-between flex-wrap gap-2">
                          <div className="flex items-center gap-2">
                            <CheckSquare className="size-3.5 text-primary shrink-0" />
                            <span className="font-mono font-bold text-foreground">{c.task_id}</span>
                            <span className="font-medium text-foreground">{c.title}</span>
                            <span className="text-xs text-muted-foreground">
                              assignee: @{c.assignee_bot}
                            </span>
                            {c.verifier_bot && (
                              <span className="text-xs text-muted-foreground">
                                • verifier: @{c.verifier_bot}
                              </span>
                            )}
                          </div>
                          <div className="flex items-center gap-2">
                            <Badge
                              tone={
                                c.status === "verified_complete"
                                  ? "green"
                                  : c.status === "ready_for_review"
                                    ? "blue"
                                    : c.status === "rejected"
                                      ? "amber"
                                      : "gray"
                              }
                            >
                              {c.status}
                            </Badge>
                            {c.evidence_receipts && c.evidence_receipts.length > 0 && (
                              <button
                                type="button"
                                onClick={() => setExpandedContractId(isExpanded ? null : c.task_id)}
                                className="text-xs text-muted-foreground hover:text-foreground flex items-center gap-0.5"
                              >
                                {c.evidence_receipts.length} Receipt(s)
                                {isExpanded ? (
                                  <ChevronDown className="size-3" />
                                ) : (
                                  <ChevronRight className="size-3" />
                                )}
                              </button>
                            )}
                          </div>
                        </div>

                        {isExpanded && c.evidence_receipts && (
                          <div className="pt-1.5 border-t border-border/50 space-y-1 font-mono text-xs">
                            {c.evidence_receipts.map((rec) => (
                              <div
                                key={`${rec.kind}-${rec.reference}-${rec.verified_by}`}
                                className="p-1.5 rounded bg-muted/50 flex items-center justify-between text-muted-foreground"
                              >
                                <span>
                                  <strong>[{rec.kind}]</strong> {rec.reference}
                                </span>
                                <span className="text-agent-status-online flex items-center gap-1">
                                  <ShieldCheck className="size-3" /> verified by @{rec.verified_by}
                                </span>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </Panel>

            {/* 5. Living Specification & ADR Viewer */}
            {livingSpec?.sections && Object.keys(livingSpec.sections).length > 0 && (
              <Panel
                title={`Living Specification: ${livingSpec.title || "Architecture & System Spec"}`}
                hint="Continually updated project architecture document maintained autonomously by specialist bots"
              >
                <div className="space-y-1.5 text-xs">
                  {Object.entries(livingSpec.sections).map(([sKey, section]) => {
                    const isExpanded = expandedSpecKey === sKey;
                    return (
                      <div
                        key={sKey}
                        className="rounded-xl border border-border/60 bg-muted/20 overflow-hidden"
                      >
                        <button
                          type="button"
                          onClick={() => setExpandedSpecKey(isExpanded ? null : sKey)}
                          className="w-full flex items-center justify-between p-2.5 hover:bg-muted/40 transition-colors text-left"
                        >
                          <div className="flex items-center gap-2">
                            <Layers className="size-3.5 text-primary shrink-0" />
                            <span className="font-semibold text-foreground">
                              {section.title || sKey}
                            </span>
                            <span className="text-xs text-muted-foreground">
                              v{section.version} by @{section.last_author_bot}
                            </span>
                          </div>
                          {isExpanded ? (
                            <ChevronDown className="size-3.5 text-muted-foreground" />
                          ) : (
                            <ChevronRight className="size-3.5 text-muted-foreground" />
                          )}
                        </button>

                        {isExpanded && (
                          <div className="p-3 border-t border-border/50 bg-background/50 text-xs leading-relaxed whitespace-pre-wrap font-mono text-muted-foreground max-h-60 overflow-y-auto">
                            {section.content}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              </Panel>
            )}

            <h2 className="pt-1 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
              Fleet &amp; evidence
            </h2>
            {/* 6. Presence & Concurrency Locks */}
            <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
              {/* Active Members & Presence */}
              <Panel
                title="Active Workforce Presence"
                hint="Registered bots & real-time assignments"
              >
                {!memberList.reported ? (
                  <p className="text-xs text-muted-foreground">
                    The Gateway did not report workforce members for this project.
                  </p>
                ) : memberList.items.length === 0 ? (
                  <EmptyState title="No bots currently joined" />
                ) : (
                  <div className="space-y-1.5">
                    {memberList.items.map((m) => (
                      <div
                        key={m.bot_name}
                        className="flex items-center justify-between p-2 rounded-lg bg-muted/40 text-xs"
                      >
                        <div>
                          <span className="font-semibold">{m.bot_name}</span>
                          <span className="text-xs text-muted-foreground ml-1.5">
                            ({m.role_in_project})
                          </span>
                        </div>
                        <div className="flex items-center gap-1.5">
                          {m.current_task_id && (
                            <span className="text-xs px-1.5 py-0.5 rounded bg-agent-status-busy/10 text-agent-status-busy font-mono">
                              {m.current_task_id}
                            </span>
                          )}
                          <Badge
                            tone={
                              m.status === "active"
                                ? "green"
                                : m.status === "blocked"
                                  ? "amber"
                                  : "gray"
                            }
                          >
                            {m.status}
                          </Badge>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </Panel>

              {/* Resource Concurrency & Locks */}
              <Panel
                title="Resource Locks (Concurrency Control)"
                hint="File, dir, and task ownership locks"
              >
                {!lockList.reported ? (
                  <p className="text-xs text-muted-foreground">
                    The Gateway did not report active locks for this project.
                  </p>
                ) : lockList.items.length === 0 ? (
                  <p className="text-xs text-muted-foreground">
                    No active locks. Workspace is clear for concurrent execution.
                  </p>
                ) : (
                  <div className="space-y-1.5">
                    {lockList.items.map((lk) => (
                      <div
                        key={lk.lock_id}
                        className="flex items-center justify-between p-2 rounded-lg bg-muted/40 text-xs font-mono"
                      >
                        <div>
                          <span className="font-semibold text-foreground">
                            {lk.scope}:{lk.path}
                          </span>
                          <span className="text-xs text-muted-foreground ml-1.5">
                            by @{lk.owner_bot}
                          </span>
                        </div>
                        <Badge tone="amber">LOCKED</Badge>
                      </div>
                    ))}
                  </div>
                )}
              </Panel>
            </div>

            {/* 7. Canary Staging Watchdog & Automated Smoke Gate */}
            <Panel
              title="Canary Staging Watchdog & Automated Gate"
              hint="Synthetic health probing before promotion to production branch"
              actions={
                <Btn variant="ghost" disabled={canaryBusy} onClick={() => void handleProbeCanary()}>
                  <Activity className="size-3 mr-1" /> Probe Ephemeral Canary
                </Btn>
              }
            >
              {canaryHistory.length === 0 ? (
                <p className="text-xs text-muted-foreground py-1">
                  No canary probes executed yet. Ephemeral staging runs on pre-merge.
                </p>
              ) : (
                <div className="space-y-1.5 text-xs">
                  {canaryHistory.map((c) => (
                    <div
                      key={c.probe_id}
                      className="flex items-center justify-between p-2 rounded-lg bg-muted/40 font-mono"
                    >
                      <div className="flex items-center gap-2">
                        <span className="font-semibold text-foreground">{c.probe_id}</span>
                        <span className="text-xs text-muted-foreground">{c.target_url}</span>
                      </div>
                      <div className="flex items-center gap-2">
                        <span className="text-xs text-muted-foreground">{c.latency_ms}ms</span>
                        <Badge tone={c.status === "healthy" ? "green" : "amber"}>{c.status}</Badge>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </Panel>

            {/* 8. Workspace Checkpoint & Warm Resume */}
            <Panel
              title={`Workspace Checkpoints & Warm Resume (${checkpoints.length})`}
              hint="Durable full-state snapshots allowing instant recovery across machine restarts"
              actions={
                <div className="flex items-center gap-1.5">
                  <input
                    value={checkpointTag}
                    onChange={(e) => setCheckpointTag(e.target.value)}
                    placeholder="tag (e.g. v1.0.0)"
                    aria-label="Checkpoint tag"
                    className="w-32 rounded-lg border border-agent-line-default bg-agent-surface-raised px-2 py-1 font-mono text-xs text-agent-ink-primary placeholder:text-agent-ink-tertiary"
                  />
                  <Btn
                    variant="primary"
                    disabled={checkpointBusy || !checkpointTag.trim()}
                    onClick={() => void handleCreateCheckpoint()}
                  >
                    <Save className="size-3 mr-1" /> Snapshot
                  </Btn>
                </div>
              }
            >
              {checkpoints.length === 0 ? (
                <p className="text-xs text-muted-foreground py-1">
                  No durable checkpoints saved yet. Click Snapshot to persist state.
                </p>
              ) : (
                <div className="space-y-1.5 text-xs">
                  {checkpoints.map((ck) => (
                    <div
                      key={ck.checkpoint_id}
                      className="flex items-center justify-between p-2 rounded-lg bg-agent-surface-raised font-mono"
                    >
                      <div>
                        <span className="font-semibold text-agent-ink-primary">
                          {ck.checkpoint_id}
                        </span>
                        <span className="text-xs text-agent-ink-secondary ml-2">[{ck.tag}]</span>
                        <span className="text-xs text-agent-ink-secondary ml-2">
                          ({ck.timestamp_iso || "recent"})
                        </span>
                      </div>
                      <Btn
                        variant="ghost"
                        disabled={checkpointBusy}
                        onClick={() => setPendingRestore(ck.checkpoint_id)}
                      >
                        <RotateCcw className="size-3 mr-1" /> Restore
                      </Btn>
                    </div>
                  ))}
                </div>
              )}
              <ConfirmDialog
                open={pendingRestore !== null}
                onCancel={() => setPendingRestore(null)}
                onConfirm={async () => {
                  if (pendingRestore === null) return;
                  await handleRestoreCheckpoint(pendingRestore);
                  setPendingRestore(null);
                }}
                title="Restore this checkpoint?"
                description={`The current workspace state is replaced by checkpoint ${pendingRestore ?? ""}. It is not backed up automatically.`}
                confirmLabel="Restore checkpoint"
                destructive
              />
            </Panel>

            {/* 9. SWE-Bench Bot Arena Leaderboard */}
            {leaderboard.length > 0 && (
              <Panel
                title="SWE-Bench Evaluation Arena & Fleet Leaderboard"
                hint="Empirical performance benchmarks calibrating task auction reputation scores"
              >
                <div className="space-y-1 text-xs font-mono">
                  <div className="grid grid-cols-5 p-1.5 text-muted-foreground font-semibold border-b border-border/50 text-xs uppercase">
                    <span>Rank</span>
                    <span>Bot Persona</span>
                    <span>Pass Rate</span>
                    <span>Avg Latency</span>
                    <span>Reputation</span>
                  </div>
                  {leaderboard.map((lb) => (
                    <div
                      key={lb.bot_name}
                      className="grid grid-cols-5 p-1.5 rounded hover:bg-muted/30 items-center"
                    >
                      <span className="flex items-center gap-1 font-bold text-foreground">
                        {lb.rank === 1 ? (
                          <Trophy className="size-3 text-agent-status-attention" />
                        ) : (
                          `#${lb.rank}`
                        )}
                      </span>
                      <span className="font-semibold text-primary">@{lb.bot_name}</span>
                      <span>{lb.pass_rate == null ? "no measured data" : `${lb.pass_rate}%`}</span>
                      <span>
                        {lb.avg_duration_seconds == null
                          ? "no measured data"
                          : `${lb.avg_duration_seconds}s`}
                      </span>
                      <span className="font-bold text-agent-status-online">
                        {lb.reputation_score == null
                          ? "no measured data"
                          : `${lb.reputation_score} pts`}
                      </span>
                    </div>
                  ))}
                </div>
              </Panel>
            )}

            {/* 10. Visual QA Evidence Receipts */}
            {visualQa.length > 0 && (
              <Panel
                title="Visual QA & Headless Browser Evidence"
                hint="Automated DOM verification and layout stability receipts"
              >
                <div className="space-y-1.5 text-xs font-mono">
                  {visualQa.map((v) => (
                    <div
                      key={v.receipt_id}
                      className="flex items-center justify-between p-2 rounded-lg bg-muted/40"
                    >
                      <div className="flex items-center gap-2">
                        <Eye className="size-3.5 text-primary" />
                        <span className="font-semibold text-foreground">{v.receipt_id}</span>
                        <span className="text-xs text-muted-foreground truncate max-w-xs">
                          {v.url}
                        </span>
                      </div>
                      <div className="flex items-center gap-2">
                        <span className="text-xs text-muted-foreground">
                          Stability: {Math.round(v.visual_stability_score * 100)}%
                        </span>
                        <Badge tone={v.passed ? "green" : "amber"}>
                          {v.passed ? "PASSED" : "FAILED"}
                        </Badge>
                      </div>
                    </div>
                  ))}
                </div>
              </Panel>
            )}

            <h2 className="pt-1 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
              Evolution previews
            </h2>
            {/* 11. AVO Genetic Optimization Lineage & Pareto Frontier */}
            <Panel
              title="AVO Lineage Preview"
              hint="Candidate records and synthetic scores are not measured correctness or production evidence."
              actions={
                <div className="flex items-center gap-1.5">
                  {/* Both badges used to invent a healthy state when the lineage had
                    not loaded: `?.length || 0` printed a measured-looking "0
                    versions" in green, and `?.supervisor_status || "Active"`
                    asserted the supervisor was running. An unmeasured lineage now
                    says so; only a value the server actually sent may read as a
                    status. */}
                  <Badge
                    tone={avoLineage ? "green" : "gray"}
                    data-avo-frontier={avoLineage ? "measured" : "unmeasured"}
                  >
                    {avoLineage
                      ? `Frontier: ${(avoLineage.pareto_frontier ?? []).length} versions`
                      : "Frontier: not reported"}
                  </Badge>
                  <Badge
                    tone={avoLineage ? "gray" : "gray"}
                    data-avo-status={avoLineage ? "reported" : "not-reported"}
                  >
                    Status:{" "}
                    {avoLineage
                      ? avoLineage.supervisor_status || "reported without a status"
                      : "not reported"}
                  </Badge>
                  <Btn variant="ghost" disabled={avoBusy} onClick={() => void handleTriggerAVO()}>
                    <Dna className="size-3 mr-1" /> Mutate & Benchmark
                  </Btn>
                </div>
              }
            >
              {!avoLineage || (avoLineage.versions ?? []).length === 0 ? (
                <p className="text-xs text-muted-foreground py-2">
                  No evolutionary mutations recorded in this workspace lineage yet. Click Mutate &
                  Benchmark to run an autonomous variation step.
                </p>
              ) : (
                <div className="space-y-2">
                  <div className="flex items-center justify-between text-xs font-mono p-2 rounded-lg bg-muted/40">
                    <span className="text-muted-foreground">
                      Lineage Head:{" "}
                      <strong className="text-primary">{avoLineage.head_id || "None"}</strong>
                    </span>
                    <span className="text-muted-foreground">
                      Committed Lineage Size:{" "}
                      <strong>{(avoLineage.versions ?? []).length} versions</strong>
                    </span>
                  </div>
                  <div className="space-y-1.5 font-mono text-xs max-h-48 overflow-y-auto">
                    {(avoLineage.versions ?? [])
                      .slice(-4)
                      .reverse()
                      .map((v) => (
                        <div
                          key={v.version_id}
                          className="p-2 rounded-lg bg-muted/30 border border-border/50 flex items-center justify-between gap-2"
                        >
                          <div className="flex items-center gap-2 truncate">
                            <span className="font-bold text-foreground">{v.version_id}</span>
                            {v.parent_id && (
                              <span className="text-xs text-muted-foreground">
                                ↳ parent: {v.parent_id}
                              </span>
                            )}
                            <span className="text-xs text-muted-foreground truncate max-w-sm font-sans">
                              {v.hypothesis}
                            </span>
                          </div>
                          <div className="flex items-center gap-2">
                            <span className="text-xs text-muted-foreground">
                              Score: {Math.round(v.composite_score * 100)}%
                            </span>
                            <Badge tone={v.correctness ? "green" : "amber"}>
                              {v.correctness ? "CORRECT" : "REJECTED"}
                            </Badge>
                          </div>
                        </div>
                      ))}
                  </div>
                </div>
              )}
            </Panel>

            {/* 12. Epistemic Belief Graph & Bayesian Calibration */}
            <Panel
              title="Epistemic Belief Graph & Bayesian Calibration"
              hint="Rigorous epistemic truth verification: Verified Facts vs Hypotheses vs Unverified Assumptions"
              actions={
                <div className="flex items-center gap-1.5">
                  <Badge
                    tone={
                      epistemicClaims.some((c) => c.status === "assumption" && !c.is_verified)
                        ? "amber"
                        : "green"
                    }
                  >
                    {epistemicClaims.filter((c) => c.status === "assumption").length} Assumptions
                  </Badge>
                  <Badge tone="green">
                    {epistemicClaims.filter((c) => c.status === "fact").length} Verified Facts
                  </Badge>
                </div>
              }
            >
              <div className="space-y-2">
                <div className="flex items-center gap-2">
                  <input
                    type="text"
                    placeholder="Assert new epistemic claim or prerequisite..."
                    value={claimText}
                    onChange={(e) => setClaimText(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") void handleAddClaim();
                    }}
                    className="flex-1 text-xs bg-muted/40 border border-border/60 rounded-lg px-2.5 py-1.5 font-sans"
                  />
                  <Btn variant="ghost" onClick={() => void handleAddClaim()}>
                    <Plus className="size-3 mr-1" /> Add Claim
                  </Btn>
                </div>
                {epistemicClaims.length === 0 ? (
                  <p className="text-xs text-muted-foreground py-1">No epistemic claims tracked.</p>
                ) : (
                  <div className="space-y-1.5 max-h-52 overflow-y-auto font-mono text-xs">
                    {epistemicClaims.map((c) => {
                      const isFact = c.status === "fact";
                      const isAssumption = c.status === "assumption";
                      const tone = isFact ? "green" : isAssumption ? "amber" : "gray";
                      return (
                        <div
                          key={c.claim_id}
                          className="p-2 rounded-lg bg-muted/30 border border-border/50 flex items-start justify-between gap-2"
                        >
                          <div className="space-y-0.5 max-w-xl">
                            <div className="flex items-center gap-2">
                              <Badge tone={tone}>{c.status.toUpperCase()}</Badge>
                              <span className="font-semibold text-foreground font-sans text-xs">
                                {c.text}
                              </span>
                            </div>
                            {c.falsification_test && (
                              <p className="text-xs text-muted-foreground">
                                Falsification test: {c.falsification_test}
                              </p>
                            )}
                            {c.supporting_evidence.length > 0 && (
                              <p className="text-xs text-agent-status-online">
                                Support ({c.supporting_evidence.length}):{" "}
                                {c.supporting_evidence[c.supporting_evidence.length - 1]}
                              </p>
                            )}
                          </div>
                          <div className="text-right shrink-0">
                            <span className="font-bold text-primary">
                              {Math.round(c.confidence * 100)}%
                            </span>
                            <p className="text-xs text-muted-foreground">posterior conf</p>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </Panel>

            {/* 13. Controlled RSI Closed-Loop Center */}
            <Panel
              title="RSI Preview"
              hint="Synthetic cycle evidence only. No measured holdout, production promotion, or completed improvement loop is established."
              actions={
                <div className="flex items-center gap-1.5">
                  <Badge tone="gray">Preview stage: {rsiStatus?.stage || "idle"}</Badge>
                  <Btn variant="ghost" disabled={rsiBusy} onClick={() => void handleTriggerRSI()}>
                    <Play className="size-3 mr-1" /> Run RSI Preview
                  </Btn>
                </div>
              }
            >
              <div className="space-y-2 text-xs font-mono">
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  <div className="p-2 rounded-lg bg-muted/40">
                    <span className="text-xs text-muted-foreground uppercase">Current Stage</span>
                    <p className="font-bold text-foreground mt-0.5">{rsiStatus?.stage || "idle"}</p>
                  </div>
                  <div className="p-2 rounded-lg bg-muted/40">
                    <span className="text-xs text-muted-foreground uppercase">Safety Kernel</span>
                    <p className="font-bold text-agent-status-attention mt-0.5">Not verified</p>
                  </div>
                  <div className="p-2 rounded-lg bg-muted/40">
                    <span className="text-xs text-muted-foreground uppercase">Holdout Gate</span>
                    <p className="font-bold text-primary mt-0.5">No measured evidence</p>
                  </div>
                  <div className="p-2 rounded-lg bg-muted/40">
                    <span className="text-xs text-muted-foreground uppercase">Active Configs</span>
                    <p className="font-bold text-foreground mt-0.5">
                      {rsiStatus ? Object.keys(rsiStatus.active_configurations || {}).length : 0}{" "}
                      components
                    </p>
                  </div>
                </div>
                {rsiStatus?.last_cycle_summary && (
                  <p className="text-xs text-muted-foreground font-sans p-2 rounded bg-muted/20 border border-border/40">
                    Preview summary: {rsiStatus.last_cycle_summary}
                  </p>
                )}
              </div>
            </Panel>

            {/* 14. Deterministic Trajectory Replayer & Time-Travel Debugger */}
            <Panel
              title="Deterministic Trajectory Replayer & Time-Travel Debugger"
              hint="Immutable SQLite execution traces with step scrubbing and historical replay"
              actions={<Badge tone="gray">{trajectories.length} Goal Trace(s)</Badge>}
            >
              {trajectories.length === 0 ? (
                <p className="text-xs text-muted-foreground py-2">
                  No execution trajectories recorded yet.
                </p>
              ) : (
                <div className="space-y-2">
                  <div className="flex items-center gap-1.5 flex-wrap">
                    {trajectories.map((tr) => (
                      <button
                        key={tr.goal_id}
                        type="button"
                        onClick={() => setActiveGoalId(tr.goal_id)}
                        className={`text-xs font-mono px-2.5 py-1 rounded-lg border ${
                          (activeGoalId || trajectories[0]?.goal_id) === tr.goal_id
                            ? "border-primary bg-primary/10 text-primary font-bold"
                            : "border-border/60 bg-muted/40 text-muted-foreground hover:text-foreground"
                        }`}
                      >
                        {tr.goal_id} ({tr.total_steps} steps)
                      </button>
                    ))}
                  </div>
                  {(() => {
                    const currentTrace =
                      trajectories.find(
                        (t) => t.goal_id === (activeGoalId || trajectories[0]?.goal_id),
                      ) || trajectories[0];
                    if (!currentTrace || currentTrace.steps.length === 0) return null;
                    return (
                      <div className="space-y-1.5 max-h-56 overflow-y-auto font-mono text-xs">
                        {currentTrace.steps.map((st) => (
                          <div
                            key={st.step_id}
                            className="p-2 rounded-lg bg-muted/30 border border-border/50 flex items-start justify-between gap-2"
                          >
                            <div className="space-y-0.5 truncate max-w-xl">
                              <div className="flex items-center gap-1.5">
                                <span className="text-muted-foreground font-bold">
                                  Step #{st.step_index}
                                </span>
                                <Badge tone={st.status === "success" ? "green" : "amber"}>
                                  {st.tool_name || "reason"}
                                </Badge>
                                <span className="text-xs text-foreground font-sans truncate">
                                  {st.thought}
                                </span>
                              </div>
                              {st.tool_output && (
                                <p className="text-xs text-muted-foreground truncate max-w-lg">
                                  Output: {st.tool_output}
                                </p>
                              )}
                            </div>
                            <Btn
                              variant="ghost"
                              onClick={() =>
                                void handleReplayTrajectory(currentTrace.goal_id, st.step_index)
                              }
                              title="Re-simulate execution forward from this historical step"
                            >
                              <RotateCcw className="size-3 mr-1" /> Replay
                            </Btn>
                          </div>
                        ))}
                      </div>
                    );
                  })()}
                </div>
              )}
            </Panel>

            {/* 15. Autonomous Perpetual Daemon & Self-Configuration Engine */}
            <Panel
              title="Self-Configuration Preview"
              hint="Goal analysis and profile suggestions do not verify changes to running agents."
              actions={
                <div className="flex items-center gap-1.5 flex-wrap">
                  {selfConfig.data?.active_profile && (
                    <>
                      <Badge tone="blue">
                        Mode: {selfConfig.data.active_profile.operating_mode}
                      </Badge>
                      <Badge tone="purple">Tier: {selfConfig.data.active_profile.model_tier}</Badge>
                      <Badge tone="cyan">{selfConfig.data.active_profile.primary_model}</Badge>
                    </>
                  )}
                  <Btn variant="ghost" onClick={() => selfConfig.reload()}>
                    <RefreshCw className="size-3 mr-1" /> Refresh
                  </Btn>
                </div>
              }
            >
              <StateBoundary error={selfConfig.error} onRetry={selfConfig.reload}>
                <div className="space-y-3 text-xs">
                  {/* Intent Analysis Input */}
                  <div className="p-3 rounded-xl border border-border/60 bg-muted/20 space-y-2">
                    <label
                      htmlFor={inferGoalInputId}
                      className="font-semibold text-foreground flex items-center gap-1.5"
                    >
                      <Sparkles className="size-3.5 text-primary" /> Autonomous Goal Intent &
                      Complexity Analyzer
                    </label>
                    <div className="flex items-center gap-2">
                      <input
                        id={inferGoalInputId}
                        type="text"
                        value={inferGoalInput}
                        onChange={(e) => setInferGoalInput(e.target.value)}
                        placeholder="Enter any complex user goal to auto-configure..."
                        className="flex-1 text-xs bg-card border border-border/60 rounded-lg px-3 py-1.5 font-mono"
                      />
                      <Btn
                        variant="primary"
                        disabled={inferringConfig}
                        onClick={() => void handleInferConfig()}
                      >
                        <Zap className="size-3 mr-1" />{" "}
                        {inferringConfig ? "Analyzing..." : "Auto-Configure"}
                      </Btn>
                    </div>

                    {/* Display Analysis Results */}
                    {lastAnalysis && (
                      <div className="mt-2 p-2.5 rounded-lg bg-card border border-primary/20 space-y-1.5 font-mono text-xs">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="font-bold text-foreground">Domain:</span>
                          <Badge tone="blue">{lastAnalysis.domain.toUpperCase()}</Badge>
                          <span className="font-bold text-foreground ml-2">Complexity:</span>
                          <Badge
                            tone={
                              lastAnalysis.complexity === "research_frontier"
                                ? "purple"
                                : lastAnalysis.complexity === "complex"
                                  ? "amber"
                                  : "green"
                            }
                          >
                            {lastAnalysis.complexity.toUpperCase()}
                          </Badge>
                          <span className="font-bold text-foreground ml-2">Risk Score:</span>
                          <Badge tone={lastAnalysis.risk_score > 0.4 ? "red" : "green"}>
                            {(lastAnalysis.risk_score * 100).toFixed(0)}%
                          </Badge>
                          <span className="font-bold text-foreground ml-2">Topology:</span>
                          <Badge tone="gray">{lastAnalysis.recommended_topology}</Badge>
                        </div>
                        <p className="text-muted-foreground font-sans">
                          <strong>Intent:</strong> {lastAnalysis.intent}
                        </p>
                        <div className="flex items-center gap-1 flex-wrap pt-1">
                          <span className="text-muted-foreground font-semibold">
                            Auto-Discovered Tools:
                          </span>
                          {lastAnalysis.tool_whitelist.map((tool) => (
                            <span
                              key={tool}
                              className="px-1.5 py-0.5 rounded bg-muted/60 text-xs text-foreground"
                            >
                              {tool}
                            </span>
                          ))}
                        </div>
                      </div>
                    )}
                  </div>

                  {/* Dynamic In-Flight Tuner */}
                  <div className="p-3 rounded-xl border border-border/60 bg-muted/20 space-y-2">
                    <div className="flex items-center justify-between">
                      <div className="font-semibold text-foreground flex items-center gap-1.5">
                        <SlidersHorizontal className="size-3.5 text-primary" /> Dynamic In-Flight
                        Parameter Tuner
                      </div>
                      <Btn
                        variant="ghost"
                        disabled={tuneBusy}
                        onClick={() => void handleTuneConfig()}
                      >
                        {tuneBusy ? "Applying..." : "Apply Dynamic Tuning"}
                      </Btn>
                    </div>
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                      <div>
                        <label htmlFor={tuneBudgetId} className="text-xs text-muted-foreground">
                          Reasoning Budget (Tokens): {tuneBudget}
                        </label>
                        <input
                          id={tuneBudgetId}
                          type="range"
                          min={1024}
                          max={32768}
                          step={1024}
                          value={tuneBudget}
                          onChange={(e) => setTuneBudget(Number(e.target.value))}
                          className="w-full mt-1"
                        />
                      </div>
                      <div>
                        <label htmlFor={tuneCompactionId} className="text-xs text-muted-foreground">
                          Context Compaction Threshold (Chars): {tuneCompaction}
                        </label>
                        <input
                          id={tuneCompactionId}
                          type="range"
                          min={10000}
                          max={120000}
                          step={5000}
                          value={tuneCompaction}
                          onChange={(e) => setTuneCompaction(Number(e.target.value))}
                          className="w-full mt-1"
                        />
                      </div>
                    </div>
                  </div>
                </div>
              </StateBoundary>
            </Panel>

            {/* 16. Recursive Agent Meta-Compiler & Self-Replication */}
            <Panel
              title="Agent Meta-Compiler Preview"
              hint="Blueprint generation and synthetic scorecards only. Runtime promotion and rollback are unavailable without measured evidence and a durable lifecycle API."
              actions={
                <div className="flex items-center gap-1.5 flex-wrap">
                  {metaLineage.data?.active_head && (
                    <Badge tone="gray">
                      Preview: Gen {metaLineage.data.active_head.generation} (
                      {metaLineage.data.active_head.architecture_tag})
                    </Badge>
                  )}
                  <Btn
                    variant="primary"
                    disabled={compilingGen}
                    onClick={() => void handleCompileNextGen()}
                  >
                    <Sparkles className="size-3 mr-1" />{" "}
                    {compilingGen ? "Synthesizing..." : "Compile Gen N+1"}
                  </Btn>
                </div>
              }
            >
              <StateBoundary error={metaLineage.error} onRetry={metaLineage.reload}>
                <div className="space-y-3 text-xs">
                  {/* Active Head Card */}
                  {metaLineage.data?.active_head && (
                    <div className="p-3 rounded-xl border border-primary/30 bg-primary/5 space-y-1.5 font-mono text-xs">
                      <div className="flex items-center justify-between flex-wrap gap-1">
                        <div className="flex items-center gap-1.5">
                          <Badge tone="green">PREVIEW HEAD</Badge>
                          <span className="font-bold text-foreground text-xs">
                            {metaLineage.data.active_head.name}
                          </span>
                          <span className="text-muted-foreground">
                            ({metaLineage.data.active_head.blueprint_id})
                          </span>
                        </div>
                        <div className="flex items-center gap-1.5">
                          <Badge tone="blue">
                            Strategy: {metaLineage.data.active_head.reasoning_strategy}
                          </Badge>
                          <Badge tone="purple">
                            Memory: {metaLineage.data.active_head.memory_layout}
                          </Badge>
                          <Badge tone="gray">
                            Synthetic score:{" "}
                            {metaLineage.data.active_scorecard?.composite_score ?? "unavailable"}
                          </Badge>
                        </div>
                      </div>
                      <p className="text-muted-foreground font-sans text-xs">
                        {metaLineage.data.active_head.system_prompt_template}
                      </p>
                    </div>
                  )}

                  {/* Specialist Synthesizers */}
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-xs font-semibold text-muted-foreground">
                      Synthesize Specialists:
                    </span>
                    <Btn
                      variant="ghost"
                      disabled={compilingGen}
                      onClick={() => void handleSynthesizeSpecialist("swe_coding")}
                    >
                      <Dna className="size-3 mr-1" /> SWE Specialist
                    </Btn>
                    <Btn
                      variant="ghost"
                      disabled={compilingGen}
                      onClick={() => void handleSynthesizeSpecialist("deep_research")}
                    >
                      <Compass className="size-3 mr-1" /> Research Specialist
                    </Btn>
                  </div>

                  {/* Generation Lineage & Benchmark Scorecards */}
                  <div className="space-y-2">
                    <span className="font-semibold text-muted-foreground text-xs">
                      Generational Lineage & Pareto Frontier:
                    </span>
                    {!paretoFrontier.reported && (
                      <p className="text-xs text-muted-foreground">
                        The Gateway did not report a Pareto frontier for this project.
                      </p>
                    )}
                    <div className="space-y-1.5 max-h-56 overflow-y-auto font-mono text-xs">
                      {paretoFrontier.items.map((bp) => {
                        const isHead =
                          bp.blueprint_id === metaLineage.data?.active_head?.blueprint_id;
                        const isBenchmarking = benchmarkingBp === bp.blueprint_id;

                        return (
                          <div
                            key={bp.blueprint_id}
                            className={`p-2 rounded-xl border flex items-center justify-between gap-2 flex-wrap ${
                              isHead
                                ? "border-primary/50 bg-primary/10"
                                : "border-border/60 bg-muted/30"
                            }`}
                          >
                            <div className="space-y-0.5 max-w-lg">
                              <div className="flex items-center gap-1.5">
                                <span className="font-bold text-foreground">
                                  Gen {bp.generation}
                                </span>
                                <span className="font-semibold text-primary">{bp.name}</span>
                                <Badge tone="gray">{bp.reasoning_strategy}</Badge>
                                {isHead && <Badge tone="green">PREVIEW HEAD</Badge>}
                              </div>
                              <p className="text-xs text-muted-foreground truncate max-w-md font-sans">
                                {bp.mutation_notes}
                              </p>
                            </div>
                            <div className="flex items-center gap-1.5 ml-auto">
                              <Btn
                                variant="ghost"
                                disabled={isBenchmarking}
                                onClick={() => void handleBenchmark(bp.blueprint_id)}
                                title="Run synthetic SWE & reasoning benchmarks"
                              >
                                <Trophy className="size-3 mr-1" />{" "}
                                {isBenchmarking ? "Evaluating..." : "Benchmark"}
                              </Btn>
                              {!isHead && (
                                <>
                                  <Btn
                                    variant="primary"
                                    disabled
                                    title="Unavailable: measured backend evidence and a durable promotion API are required"
                                  >
                                    <CheckCircle2 className="size-3 mr-1" /> Promotion unavailable
                                  </Btn>
                                  <Btn
                                    variant="ghost"
                                    disabled
                                    title="Unavailable: no verified runtime rollback contract"
                                  >
                                    <RotateCcw className="size-3 mr-1" /> Rollback
                                  </Btn>
                                </>
                              )}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </div>
                </div>
              </StateBoundary>
            </Panel>

            {/* 17. Perpetual Never-Ending Autonomous Daemon ("Will Never Stop") */}
            <Panel
              title="Perpetual Daemon Preview"
              hint="Preview counters and simulated progress do not establish durable task execution, recovery, or a completed improvement loop."
              actions={
                <div className="flex items-center gap-1.5 flex-wrap">
                  {perpetualStatus.data?.telemetry && (
                    <>
                      <Badge
                        tone={
                          perpetualStatus.data.telemetry.state === "running" ? "green" : "amber"
                        }
                      >
                        State: {perpetualStatus.data.telemetry.state.toUpperCase()}
                      </Badge>
                      <Badge tone="cyan">
                        Heartbeat: #{perpetualStatus.data.telemetry.heartbeat_count}
                      </Badge>
                    </>
                  )}
                  <Btn
                    variant={
                      perpetualStatus.data?.telemetry.state === "running" ? "ghost" : "primary"
                    }
                    disabled={perpetualBusy}
                    onClick={() =>
                      void handleToggleDaemon(perpetualStatus.data?.telemetry.state === "running")
                    }
                  >
                    {perpetualStatus.data?.telemetry.state === "running"
                      ? "Pause Daemon"
                      : "Resume Daemon"}
                  </Btn>
                  <Btn
                    variant="ghost"
                    disabled={perpetualBusy}
                    onClick={() => void handleHeartbeat()}
                  >
                    <Play className="size-3 mr-1" /> Pulse Heartbeat
                  </Btn>
                </div>
              }
            >
              <StateBoundary error={perpetualStatus.error} onRetry={perpetualStatus.reload}>
                <div className="space-y-3 text-xs">
                  {/* Telemetry Vitals Grid */}
                  {perpetualStatus.data?.telemetry && (
                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 font-mono">
                      <div className="p-2 rounded-lg bg-muted/40">
                        <span className="text-xs text-muted-foreground uppercase">
                          Daemon Uptime
                        </span>
                        <p className="font-bold text-foreground mt-0.5">
                          {perpetualStatus.data.telemetry.uptime_seconds}s
                        </p>
                      </div>
                      <div className="p-2 rounded-lg bg-muted/40">
                        <span className="text-xs text-muted-foreground uppercase">
                          Tasks Discovered
                        </span>
                        <p className="font-bold text-primary mt-0.5">
                          {perpetualStatus.data.telemetry.total_tasks_discovered}
                        </p>
                      </div>
                      <div className="p-2 rounded-lg bg-muted/40">
                        <span className="text-xs text-muted-foreground uppercase">
                          Tasks Completed
                        </span>
                        <p className="font-bold text-agent-status-online mt-0.5">
                          {perpetualStatus.data.telemetry.tasks_completed_count}
                        </p>
                      </div>
                      <div className="p-2 rounded-lg bg-muted/40">
                        <span className="text-xs text-muted-foreground uppercase">
                          Deadlocks Resolved
                        </span>
                        <p className="font-bold text-agent-accent-2 mt-0.5">
                          {perpetualStatus.data.telemetry.stagnation_incidents_recovered}
                        </p>
                      </div>
                    </div>
                  )}

                  {/* Active Perpetual Goal & Progress Bar */}
                  {perpetualStatus.data?.active_goal && (
                    <div className="p-3 rounded-xl border border-border/60 bg-muted/20 space-y-2">
                      <div className="flex items-center justify-between flex-wrap gap-1">
                        <div>
                          <span className="font-bold text-foreground text-xs">
                            {perpetualStatus.data.active_goal.title}
                          </span>
                          <p className="text-xs text-muted-foreground font-sans mt-0.5">
                            {perpetualStatus.data.active_goal.description}
                          </p>
                        </div>
                        <Badge tone="green">
                          {perpetualStatus.data.active_goal.progress_percent}% Complete
                        </Badge>
                      </div>
                      <div className="w-full bg-muted/60 rounded-full h-1.5 overflow-hidden">
                        <div
                          className="bg-primary h-1.5 transition-all duration-500"
                          style={{ width: `${perpetualStatus.data.active_goal.progress_percent}%` }}
                        />
                      </div>
                    </div>
                  )}

                  {/* Add New Perpetual Goal Form */}
                  <div className="p-2.5 rounded-xl border border-border/60 bg-muted/10 space-y-1.5">
                    <label
                      htmlFor={newGoalTitleId}
                      className="font-semibold text-foreground text-xs flex items-center gap-1.5"
                    >
                      <Plus className="size-3 text-primary" /> Queue New Continuous Perpetual Goal
                    </label>
                    <div className="flex items-center gap-2">
                      <input
                        id={newGoalTitleId}
                        type="text"
                        value={newGoalTitle}
                        onChange={(e) => setNewGoalTitle(e.target.value)}
                        placeholder="Enter new continuous objective (e.g. Zero-Regression Automated Refactoring)..."
                        className="flex-1 text-xs bg-card border border-border/60 rounded-lg px-3 py-1 font-mono"
                        onKeyDown={(e) => {
                          if (e.key === "Enter") void handleCreateGoal();
                        }}
                      />
                      <Btn
                        variant="primary"
                        disabled={!newGoalTitle.trim() || perpetualBusy}
                        onClick={() => void handleCreateGoal()}
                      >
                        <Plus className="size-3 mr-1" /> Add Goal
                      </Btn>
                    </div>
                  </div>

                  {/* Autonomous Task Discovery Queue */}
                  <div className="space-y-2">
                    <div className="flex items-center justify-between">
                      <span className="font-semibold text-muted-foreground text-xs">
                        Proactively Discovered Tasks Queue:
                      </span>
                      <div className="flex items-center gap-1.5">
                        <Btn
                          variant="ghost"
                          disabled={perpetualBusy}
                          onClick={() => void handleDiscover()}
                        >
                          <Zap className="size-3 mr-1" /> Discover New Tasks
                        </Btn>
                        <Btn
                          variant="ghost"
                          disabled={perpetualBusy}
                          onClick={() => void handleConsolidate()}
                        >
                          <Repeat className="size-3 mr-1" /> Consolidate Memory
                        </Btn>
                      </div>
                    </div>

                    <div className="space-y-1.5 max-h-48 overflow-y-auto font-mono text-xs">
                      {reportedList(perpetualStatus.data?.tasks).items.map((task) => (
                        <div
                          key={task.task_id}
                          className="p-2 rounded-lg bg-muted/30 border border-border/40 flex items-center justify-between gap-2"
                        >
                          <div className="flex items-center gap-2 truncate max-w-lg">
                            <Badge tone={task.status === "completed" ? "green" : "blue"}>
                              {task.status}
                            </Badge>
                            <Badge tone="gray">{task.source}</Badge>
                            <span className="text-foreground font-sans truncate">{task.title}</span>
                          </div>
                          <span className="text-xs text-muted-foreground whitespace-nowrap">
                            Priority: {task.priority}
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>

                  {/* Stagnation Watchdog Incidents */}
                  {perpetualStatus.data?.stagnation_incidents &&
                    perpetualStatus.data.stagnation_incidents.length > 0 && (
                      <div className="p-2.5 rounded-lg border border-agent-status-attention/30 bg-agent-status-attention/5 space-y-1 font-mono text-xs">
                        <span className="font-bold text-agent-status-attention flex items-center gap-1">
                          <ShieldAlert className="size-3" /> Keel Stagnation Watchdog Interventions:
                        </span>
                        {perpetualStatus.data.stagnation_incidents.map((inc) => (
                          <div
                            key={inc.incident_id}
                            className="flex items-center gap-2 text-muted-foreground"
                          >
                            <span>• Repeated: {inc.repeated_action}</span>
                            <span className="text-primary font-bold">
                              Intervention: {inc.recovery_action_taken}
                            </span>
                          </div>
                        ))}
                      </div>
                    )}
                </div>
              </StateBoundary>
            </Panel>

            <h2 className="pt-1 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
              Audit trail
            </h2>
            {/* 18. Flight Recorder Stream */}
            <Panel
              title="Flight Recorder (Event Stream)"
              hint="Audit timeline of autonomous decisions and tool operations"
            >
              {!eventList.reported ? (
                <p className="text-xs text-muted-foreground">
                  The Gateway did not report an event stream for this project.
                </p>
              ) : eventList.items.length === 0 ? (
                <p className="text-xs text-muted-foreground">
                  No recent events recorded for this project.
                </p>
              ) : (
                <div className="max-h-60 overflow-y-auto space-y-1 font-mono text-xs">
                  {eventList.items
                    .slice(-15)
                    .reverse()
                    .map((ev, index) => (
                      <div
                        key={`${ev.event_id ?? "evt"}-${ev.seq ?? index}`}
                        className="p-1.5 rounded bg-muted/30 flex items-start gap-2"
                      >
                        <span className="text-muted-foreground">#{ev.seq}</span>
                        <span className="font-semibold text-primary">{ev.type}</span>
                        <span className="text-muted-foreground">by @{ev.actor}</span>
                        <span className="text-xs text-muted-foreground/80 ml-auto truncate max-w-xs">
                          {JSON.stringify(ev.payload || {})}
                        </span>
                      </div>
                    ))}
                </div>
              )}
            </Panel>
          </div>
        ) : null}
      </StateBoundary>
    </div>
  );
}

/** The detail pane for one queue: exactly the content the old tab rendered. */
function QueueDetail(props: {
  queue: TabId;
  bots: WorkforceBot[];
  focusedProjectId: string | null;
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
  refreshToken: number;
}) {
  switch (props.queue) {
    case "warroom":
      return (
        <WarRoomTab
          focusedProjectId={props.focusedProjectId}
          onOpenProjectDetails={props.onOpenProjectDetails}
          refreshToken={props.refreshToken}
        />
      );
    case "inbox":
      return <InboxTab bots={props.bots} refreshToken={props.refreshToken} />;
    case "presence":
      return (
        <PresenceTab
          focusedProjectId={props.focusedProjectId}
          onOpenProjectDetails={props.onOpenProjectDetails}
          refreshToken={props.refreshToken}
        />
      );
    case "curator":
      return <CuratorTab refreshToken={props.refreshToken} />;
    case "automation":
      return <AutomationTab refreshToken={props.refreshToken} />;
    case "oversight":
      return <OversightTab refreshToken={props.refreshToken} />;
    case "insights":
      return <InsightsTab refreshToken={props.refreshToken} />;
  }
}

/**
 * The Workforce page: one queue tab at a time over the shared PageHeader /
 * PageTabs skeleton.
 *
 * Every queue keeps the content the old tab rendered, and the tabpanel is
 * labelled by the queue it shows. Selection starts on the war room because
 * that was the section's opening tab.
 */
export function WorkforceSection(props: {
  bots: WorkforceBot[];
  focusedProjectId: string | null;
  /** Open the project these controls act on, in full, without leaving the tab. */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
}) {
  const [selected, setSelected] = useState<TabId>("warroom");
  const [query, setQuery] = useState("");
  const [refreshToken, setRefreshToken] = useState(0);

  const queues = filterQueues(QUEUES, query);
  const selectedQueue = queues.find((queue) => queue.id === selected) ?? null;

  /**
   * Keep the search and the selection consistent: narrowing the roster to a
   * set that no longer contains the open queue moves to its first match, and
   * clearing the search restores the whole roster without losing the choice.
   */
  const changeQuery = (next: string) => {
    setQuery(next);
    const matches = filterQueues(QUEUES, next);
    const first = matches[0];
    if (first && !matches.some((queue) => queue.id === selected)) setSelected(first.id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Workforce"
          description="Seven queues over one autonomous workforce, from war-room telemetry to oversight and insights."
          actions={
            <Btn
              variant="ghost"
              onClick={() => setRefreshToken((token) => token + 1)}
              title="Re-read the selected queue's data"
            >
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <div className="flex flex-col gap-2">
              <SearchField
                value={query}
                onChange={changeQuery}
                aria-label="Search workforce queues"
                placeholder="Search queues…"
                clearLabel="Clear queue search"
                className="max-w-sm"
              />
              <PageTabs
                aria-label="Workforce queues"
                variant="segmented"
                value={selected}
                onChange={(id) => {
                  const next = queues.find((queue) => queue.id === id);
                  if (next) setSelected(next.id);
                }}
                items={queues.map((queue) => ({ id: queue.id, label: queue.label }))}
              />
            </div>
          }
        />
        {selectedQueue ? (
          <div role="tabpanel" aria-label={selectedQueue.label} className="flex flex-col gap-3">
            <p className="text-xs text-agent-ink-tertiary">{selectedQueue.hint}</p>
            <QueueDetail
              queue={selectedQueue.id}
              bots={props.bots}
              focusedProjectId={props.focusedProjectId}
              onOpenProjectDetails={props.onOpenProjectDetails}
              refreshToken={refreshToken}
            />
          </div>
        ) : (
          <p className="rounded-xl border border-dashed border-agent-line-subtle px-3 py-4 text-xs text-agent-ink-secondary">
            No queue matches “{query}”. Try “war room”, “inbox”, “skills”, or clear the search.
          </p>
        )}
      </div>
    </div>
  );
}
