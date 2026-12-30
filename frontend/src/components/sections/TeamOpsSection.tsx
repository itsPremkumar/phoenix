"use client";
import { Bot, Inbox, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { usePendingFeedback } from "@/components/hooks/use-pending-feedback";
import { PageHeader, PageTabs } from "@/components/patterns";
import { PendingActionDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { ArenaTab } from "@/components/teamops/arena-tab";
import { CompanyPanel } from "@/components/teamops/company-panel";
import { GroupsPanel } from "@/components/teamops/groups-panel";
import { InboxPanel } from "@/components/teamops/inbox-panel";
import { JobsPanel } from "@/components/teamops/jobs-panel";
import { OpsConsole } from "@/components/teamops/ops-console";
import { OpsCard, type ReadErrorMap, type WorkbenchConfirm } from "@/components/teamops/shared";
import { SwarmsPanel } from "@/components/teamops/swarms-panel";
import { WorkerFleetPanel } from "@/components/teamops/worker-fleet-panel";
import { Btn, ErrorBox, Notice } from "@/components/ui";
import { errMsg } from "@/lib/http";
import { serverReason } from "@/lib/server-reasons";
import type { GroupRoom } from "@/lib/teamops";
import {
  companyKpis,
  executiveDigest,
  hasRefreshableSwarms,
  type Job,
  listGroups,
  listJobs,
  listMcpTasks,
  listSwarms,
  listWorkers,
  type Swarm,
  type WorkerFleet,
} from "@/lib/teamops";
import { useNoticeTimer } from "@/lib/use-notice";
import { followVisibility } from "@/lib/visibility";

// The design tests load this module and call these helpers directly; they stay
// re-exported from their one definition in the console module.
export { killSwitchView, teamOpsSummary } from "@/components/teamops/ops-console";

type SubTab = "groups" | "workers" | "inbox" | "swarms" | "arena" | "jobs" | "company";

export { swarmActions } from "@/components/teamops/shared";

/* ═══ Team workbench ═══════════════════════════════════════════════════════
 * The pre-existing group, swarm, job, inbox and company surfaces. They keep
 * their own reads and actions below the console.
 * ═══════════════════════════════════════════════════════════════════════ */

/**
 * One failure flag per read, so a failed read names itself.
 *
 * The named keys are the reads this section performs; the index signature
 * keeps the tab counter (`readErrors[key]`) working for any key.
 */
export function TeamOpsSection(props: {
  threadId: string | null;
  mcpTasksAvailable: boolean | null;
}) {
  const [tab, setTab] = useState<SubTab>("groups");
  const [loading, setLoading, error, setError, notice, setNotice] = usePendingFeedback(true);
  /** Bumped by the page-level Refresh so the operations console re-reads too. */
  const [opsRefresh, setOpsRefresh] = useState(0);
  /** Destructive-action confirmation rendered by the app's ConfirmDialog. */
  const [confirm, setConfirm] = useState<WorkbenchConfirm | null>(null);

  const [groups, setGroups] = useState<GroupRoom[]>([]);
  const [workerFleet, setWorkerFleet] = useState<WorkerFleet | null>(null);

  const [swarms, setSwarms] = useState<Swarm[]>([]);
  const refreshingSwarmsRef = useRef(false);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [mcpTasks, setMcpTasks] = useState<Array<Record<string, unknown>>>([]);
  const [digest, setDigest] = useState("");
  const [kpis, setKpis] = useState<Array<Record<string, unknown>>>([]);
  /**
   * One flag per read, so a failure names ITSELF.
   *
   * `load()` used to wrap six independent reads in one `try`, so a
   * `/company/kpis` 500 set a single section-wide error while groups, swarms
   * and jobs still rendered, and the message could not say which read had
   * failed — the operator could not tell a KPI outage from a group-room one.
   * `MessagesSection` already models this with per-list flags
   * (MessagesSection.tsx:44-50); this is the same house pattern.
   */
  const [readErrors, setReadErrors] = useState<ReadErrorMap>({
    groups: null,
    workers: null,
    swarms: null,
    jobs: null,
    mcp: null,
    digest: null,
    kpis: null,
  });
  const markRead = useCallback(
    (key: string, value: string | null) => setReadErrors((prev) => ({ ...prev, [key]: value })),
    [],
  );

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    // Each read below settles independently: one failed fetch flags only that
    // list as unavailable, never a silent empty array that reads as "the server
    // said there is nothing" — and a /jobs 500 no longer discards the group and
    // swarm lists that already resolved. Every branch discloses its own reason.
    //
    // The `catch` is the net for anything that escapes them (a synchronous
    // throw while applying a malformed payload, say), so a failure can never
    // become an unhandled rejection with nothing on screen. It is kept as a
    // bare one-liner because
    // `test_fe_audit_teamops_read_honesty.test.mjs` pins its exact shape.
    try {
      const [g, w, s, j] = await Promise.allSettled([
        listGroups(),
        listWorkers(),
        listSwarms(),
        listJobs(),
      ]);
      if (g.status === "fulfilled") {
        setGroups(g.value);
        markRead("groups", null);
      } else {
        setGroups([]);
        markRead("groups", errMsg(g.reason));
      }
      if (w.status === "fulfilled") {
        setWorkerFleet(w.value);
        markRead("workers", null);
      } else {
        setWorkerFleet(null);
        markRead("workers", errMsg(w.reason));
      }
      if (s.status === "fulfilled") {
        setSwarms(s.value);
        markRead("swarms", null);
      } else {
        setSwarms([]);
        markRead("swarms", errMsg(s.reason));
      }
      if (j.status === "fulfilled") {
        setJobs(j.value);
        markRead("jobs", null);
      } else {
        setJobs([]);
        markRead("jobs", errMsg(j.reason));
      }

      if (props.threadId && props.mcpTasksAvailable) {
        try {
          setMcpTasks(await listMcpTasks(props.threadId));
          markRead("mcp", null);
        } catch (e) {
          setMcpTasks([]);
          markRead("mcp", errMsg(e));
        }
      } else {
        setMcpTasks([]);
        markRead("mcp", null);
      }

      const [d, k] = await Promise.allSettled([executiveDigest(), companyKpis()]);
      // `serverReason` keeps the Gateway's own sentence. Both reads 404 with
      // "No active organizations found" when no company is bootstrapped, and
      // `errMsg` would print "it may have been deleted" — a different claim.
      if (d.status === "fulfilled") {
        setDigest(d.value);
        markRead("digest", null);
      } else {
        setDigest("");
        markRead("digest", serverReason(d.reason));
      }
      if (k.status === "fulfilled") {
        setKpis(k.value);
        markRead("kpis", null);
      } else {
        setKpis([]);
        markRead("kpis", serverReason(k.reason));
      }
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [markRead, props.threadId, props.mcpTasksAvailable, setError, setLoading]);

  const refreshSwarms = useCallback(async () => {
    if (refreshingSwarmsRef.current) return;
    refreshingSwarmsRef.current = true;
    try {
      setSwarms(await listSwarms());
      setReadErrors((prev) => ({ ...prev, swarms: null }));
    } catch (e) {
      setReadErrors((prev) => ({ ...prev, swarms: errMsg(e) }));
    } finally {
      refreshingSwarmsRef.current = false;
    }
  }, []);

  useInitialLoad(load);

  // A lifecycle action returns when dispatch is accepted, not when the swarm
  // finishes. Refresh only this list while any swarm is non-terminal so the
  // operator sees worker progress and final state without refreshing all Team
  // Ops panels or relying on a manual page refresh. The helper pauses the
  // cadence in a hidden tab and catches up as soon as the tab is shown again.
  const shouldRefreshSwarms = hasRefreshableSwarms(swarms);
  useEffect(() => {
    if (!shouldRefreshSwarms) return;
    return followVisibility(
      () =>
        window.setInterval(() => {
          void refreshSwarms();
        }, 3_000),
      () => {
        void refreshSwarms();
      },
    );
  }, [shouldRefreshSwarms, refreshSwarms]);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const act = async (fn: () => Promise<void>, ok?: string) => {
    try {
      await fn();
      if (ok) flash(ok);
      await load();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  /** One page-level refresh for the console and the workbench together. */
  const refreshAll = () => {
    setOpsRefresh((count) => count + 1);
    void load();
  };

  /**
   * A tab count is a measurement. While its read is in flight, or after it
   * failed, the count is not zero — nothing has been measured. The tab used to
   * read "Group chats (0)" on first paint and again whenever the read failed,
   * which is a claim the server never made.
   */
  const tabCount = (n: number, key: string) => (loading ? "…" : readErrors[key] ? "?" : String(n));

  const tabs: Array<{ id: SubTab; label: string }> = [
    { id: "groups", label: `Group chats (${tabCount(groups.length, "groups")})` },
    {
      id: "workers",
      label: `Workers (${tabCount(workerFleet?.summary.reported ?? 0, "workers")})`,
    },
    { id: "inbox", label: "Agent inbox" },
    { id: "swarms", label: `Swarms (${tabCount(swarms.length, "swarms")})` },
    { id: "arena", label: "Arena" },
    { id: "jobs", label: `Jobs (${tabCount(jobs.length, "jobs")})` },
    { id: "company", label: "Company" },
  ];

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = tabs.find((item) => item.id === id);
    if (next) setTab(next.id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto px-4 py-5 w-full sm:px-6">
      <div className="mx-auto max-w-7xl space-y-6">
        <PageHeader
          title="Team Ops"
          description="Run the bot team like a manager: watch fleet health, stop or pause work, move tasks between bots, and review the organization and its audit trail."
          actions={
            <Btn variant="ghost" onClick={refreshAll}>
              <RefreshCw className="size-3.5" aria-hidden="true" /> Refresh
            </Btn>
          }
        />

        <section aria-labelledby="teamops-war-room-heading" className="space-y-4">
          <div>
            <h2
              id="teamops-war-room-heading"
              className="text-base font-semibold text-agent-ink-primary"
            >
              War room
            </h2>
            <p className="mt-0.5 max-w-2xl text-xs text-agent-ink-secondary">
              Fleet health, the emergency stop, bot handoffs, matching and the organization&apos;s
              audit trail.
            </p>
          </div>
          <OpsConsole
            bots={workerFleet?.workers ?? null}
            botsLoading={loading && workerFleet === null}
            botsError={readErrors.workers ?? null}
            onRetryBots={() => void load()}
            refreshToken={opsRefresh}
          />
        </section>

        <section
          aria-labelledby="team-workbench-heading"
          className="space-y-4 border-t border-agent-line-subtle pt-6"
        >
          <div>
            <h2
              id="team-workbench-heading"
              className="text-base font-semibold text-agent-ink-primary"
            >
              Team workbench
            </h2>
            <p className="mt-0.5 max-w-2xl text-xs text-agent-ink-secondary">
              Several agents working together: group chats with turn-taking, swarms for parallel
              jobs, background jobs, and the autonomous-company briefing.
            </p>
          </div>
          {error && <ErrorBox message={error} onRetry={() => void load()} />}
          {/* Each read names itself, so "the Gateway is down" is never the whole
          story and no list silently reports an empty result for a failure. */}
          {readErrors.groups && (
            <ErrorBox
              message={`Group rooms unavailable — failed to load, not empty. (${readErrors.groups})`}
              onRetry={() => void load()}
            />
          )}
          {readErrors.workers && (
            <ErrorBox
              message={`Worker fleet unavailable — heartbeat records could not be loaded. (${readErrors.workers})`}
              onRetry={() => void load()}
            />
          )}
          {readErrors.swarms && (
            <ErrorBox
              message={`Swarms unavailable — failed to load, not empty. (${readErrors.swarms})`}
              onRetry={() => void load()}
            />
          )}
          {readErrors.jobs && (
            <ErrorBox
              message={`Background jobs unavailable — failed to load, not empty. (${readErrors.jobs})`}
              onRetry={() => void load()}
            />
          )}
          {readErrors.mcp && (
            <ErrorBox
              message={`Durable tool tasks unavailable — failed to load, not empty. (${readErrors.mcp})`}
              onRetry={() => void load()}
            />
          )}
          {readErrors.digest && (
            <ErrorBox
              message={`Executive briefing unavailable — failed to load. (${readErrors.digest})`}
              onRetry={() => void load()}
            />
          )}
          {readErrors.kpis && (
            <ErrorBox
              message={`Key figures unavailable — failed to load, not zero. (${readErrors.kpis})`}
              onRetry={() => void load()}
            />
          )}
          {notice && <Notice message={notice} />}

          <PageTabs
            items={tabs}
            value={tab}
            onChange={selectTab}
            variant="underline"
            aria-label="Team workbench views"
          />

          {tab === "workers" ? (
            <div role="tabpanel" aria-label="Workers" className="focus-visible:outline-none">
              <OpsCard
                id="teamops-workers"
                title="Worker fleet"
                description="Heartbeat-backed inventory of the workers the Gateway reports."
                icon={<Bot className="size-4" />}
              >
                <WorkerFleetPanel
                  fleet={workerFleet ?? null}
                  error={readErrors.workers ?? null}
                  onRefresh={() => void load()}
                />
              </OpsCard>
            </div>
          ) : tab === "groups" ? (
            <GroupsPanel
              groups={groups}
              loading={loading}
              readErrors={readErrors}
              load={load}
              act={act}
              flash={flash}
              setError={setError}
            />
          ) : tab === "arena" ? (
            <ArenaTab />
          ) : tab === "swarms" ? (
            <SwarmsPanel
              loading={loading}
              readErrors={readErrors}
              load={load}
              act={act}
              setError={setError}
              swarms={swarms}
              workerFleet={workerFleet}
            />
          ) : tab === "jobs" ? (
            <JobsPanel
              loading={loading}
              readErrors={readErrors}
              load={load}
              act={act}
              mcpTasksAvailable={props.mcpTasksAvailable}
              mcpTasks={mcpTasks}
              jobs={jobs}
              setConfirm={setConfirm}
            />
          ) : tab === "inbox" ? (
            <div role="tabpanel" aria-label="Agent inbox" className="focus-visible:outline-none">
              <OpsCard
                id="teamops-inbox"
                title="Agent inbox"
                description="Register the agents in this chat and read or send their messages."
                icon={<Inbox className="size-4" />}
              >
                <InboxPanel threadId={props.threadId} onError={setError} />
              </OpsCard>
            </div>
          ) : tab === "company" ? (
            <CompanyPanel digest={digest} kpis={kpis} readErrors={readErrors} setError={setError} />
          ) : null}

          <PendingActionDialog pending={confirm} onClose={() => setConfirm(null)} />
        </section>
      </div>
    </div>
  );
}
