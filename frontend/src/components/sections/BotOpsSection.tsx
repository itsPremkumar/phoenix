"use client";
import { OctagonAlert, Pause, Play, RefreshCw } from "lucide-react";

import { useCallback, useEffect, useState } from "react";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { PendingActionDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Badge, Btn, EmptyState, ErrorBox, inputCls, Notice, SkeletonList } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  fleetHealth,
  handoffTask,
  type KillSwitchState,
  killSwitchState,
  matchBots,
  orgChart,
  orgEvents,
  pauseBot,
  resumeBot,
  setKillSwitch,
} from "@/lib/teamops";
import { useNoticeTimer } from "@/lib/use-notice";
import { followVisibility } from "@/lib/visibility";
import type { BotProfile } from "@/types/bots";
import { SectionTabPanel } from "./SectionTabPanel";

/**
 * The emergency-stop card's wording and colour, as a pure function.
 *
 * Three states, because "off" and "unknown" are different facts and only one of
 * them may wear a green badge. The old ternary could only ever produce the
 * second branch: `killSwitchState` looked for fields the Gateway does not send
 * and returned a hardcoded `false`, so a green "running" badge was painted from
 * a constant and an engaged stop was unreachable in the UI.
 */
export function killSwitchView(kill: KillSwitchState): {
  heading: string;
  badge: string;
  tone: "green" | "gray" | undefined;
  engaged: boolean;
  note: string | null;
} {
  if (kill.active === null) {
    return {
      heading: "Emergency stop state unknown",
      badge: "state unknown",
      tone: "gray",
      engaged: false,
      note: "The Gateway did not report its emergency-stop state, so this panel cannot say whether the team is halted. Retry to resolve it.",
    };
  }
  if (kill.active) {
    return {
      heading: "Emergency stop is ENGAGED — all bots halted",
      badge: "stopped",
      tone: undefined,
      engaged: true,
      note: kill.reason ? `Reason: ${kill.reason}` : null,
    };
  }
  return {
    heading: "Emergency stop is off — team working normally",
    badge: "running",
    tone: "green",
    engaged: false,
    note: null,
  };
}

/** The page's real domains; every tab is one `role="tabpanel"` below. */
type OpsTab = "roster" | "routing" | "health" | "activity";

const TAB_LABELS: Record<OpsTab, string> = {
  roster: "Roster",
  routing: "Routing",
  health: "Health",
  activity: "Activity",
};

const TAB_IDS: OpsTab[] = ["roster", "routing", "health", "activity"];

/** The four independent server reads this page performs. */
type ReadId = "chart" | "health" | "kill" | "events";

interface ReadStatus {
  loading: boolean;
  error: string | null;
}

const INITIAL_READS: Record<ReadId, ReadStatus> = {
  chart: { loading: true, error: null },
  health: { loading: true, error: null },
  kill: { loading: true, error: null },
  events: { loading: true, error: null },
};

function BotSelectRow(props: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  bots: BotProfile[];
}) {
  return (
    <SettingsRow label={props.label}>
      <select
        value={props.value}
        onChange={(e) => props.onChange(e.target.value)}
        className={`${inputCls} w-44 max-w-full`}
      >
        <option value="">Pick…</option>
        {props.bots.map((b) => (
          <option key={b.name} value={b.name}>
            {b.display_name || b.name}
          </option>
        ))}
      </select>
    </SettingsRow>
  );
}

function GatewayJsonCard(props: {
  title: string;
  description: string;
  read: ReadStatus;
  value: Record<string, unknown> | null;
  emptyMessage: string;
  errorPrefix: string;
  onRetry: () => void;
}) {
  return (
    <SettingsCard title={props.title} description={props.description}>
      <StateBoundary
        loading={props.read.loading}
        error={props.read.error === null ? null : `${props.errorPrefix}: ${props.read.error}`}
        empty={props.value === null}
        emptyState={<p className="py-3 text-xs text-muted-foreground">{props.emptyMessage}</p>}
        skeleton={
          <div className="py-3">
            <SkeletonList rows={2} />
          </div>
        }
        onRetry={props.onRetry}
      >
        <div className="py-3">
          <pre className="text-xs font-mono whitespace-pre-wrap max-h-56 overflow-y-auto rounded-xl bg-muted/40 p-3">
            {JSON.stringify(props.value, null, 2).slice(0, 4000)}
          </pre>
        </div>
      </StateBoundary>
    </SettingsCard>
  );
}

export function BotOpsSection(props: { bots: BotProfile[]; onRefreshBots: () => void }) {
  const onRefreshBots = props.onRefreshBots;
  const [tab, setTab] = useState<OpsTab>("roster");
  const [chart, setChart] = useState<Record<string, unknown> | null>(null);
  const [health, setHealth] = useState<Record<string, unknown> | null>(null);
  // `active: null` = the Gateway's stop state is UNKNOWN, which is a different
  // claim from `false` ("off"). The seed used to be `{active:false}`, so a
  // green "running" badge was on screen before the first read resolved — and
  // the read could only ever produce `false` anyway.
  const [kill, setKill] = useState<KillSwitchState>({
    active: null,
    detail: "",
    reason: null,
    paused_count: null,
  });
  const [events, setEvents] = useState<Array<Record<string, unknown>>>([]);
  const [reads, setReads] = useState<Record<ReadId, ReadStatus>>(INITIAL_READS);
  const [notice, setNotice] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [handoff, setHandoff] = useState({ task_id: "", from_bot: "", to_bot: "", objective: "" });
  const [matchQuery, setMatchQuery] = useState("");
  const [matches, setMatches] = useState<Array<Record<string, unknown>>>([]);
  const [matchSearched, setMatchSearched] = useState(false);
  const [matchLoading, setMatchLoading] = useState(false);
  const [matchError, setMatchError] = useState<string | null>(null);
  const killView = killSwitchView(kill);
  /**
   * The browser confirm() replaced by the app's ConfirmDialog. Each entry owns
   * the sentence and the action, so a destructive control asks once, in the
   * product's own dialog, instead of through a blocking native prompt.
   */
  const [confirm, setConfirm] = useState<null | {
    title: string;
    description?: string;
    confirmLabel: string;
    destructive?: boolean;
    run: () => Promise<void>;
  }>(null);

  const setRead = useCallback((id: ReadId, next: ReadStatus) => {
    setReads((prev) => ({ ...prev, [id]: next }));
  }, []);

  /**
   * Four reads, four outcomes: a failed audit-trail read must not blank the
   * emergency stop, and a slow chart must not hold the roster back.
   *
   * `refresh` is the background poll: it keeps the previous content on screen
   * instead of swapping cards for skeletons, which would unmount the handoff
   * and match forms and drop keyboard focus mid-typing.
   */
  const loadRead = useCallback(
    async <T,>(
      id: ReadId,
      read: () => Promise<T>,
      apply: (value: T) => void,
      opts?: { refresh?: boolean },
    ) => {
      if (!opts?.refresh) setRead(id, { loading: true, error: null });
      try {
        apply(await read());
        setRead(id, { loading: false, error: null });
      } catch (e) {
        setRead(id, { loading: false, error: errMsg(e) });
      }
    },
    [setRead],
  );
  const loadChart = useCallback(
    (opts?: { refresh?: boolean }) => loadRead("chart", orgChart, setChart, opts),
    [loadRead],
  );
  const loadHealth = useCallback(
    (opts?: { refresh?: boolean }) => loadRead("health", fleetHealth, setHealth, opts),
    [loadRead],
  );
  const loadKill = useCallback(
    (opts?: { refresh?: boolean }) => loadRead("kill", killSwitchState, setKill, opts),
    [loadRead],
  );
  const loadEvents = useCallback(
    (opts?: { refresh?: boolean }) => loadRead("events", () => orgEvents(20), setEvents, opts),
    [loadRead],
  );
  const loadAll = useCallback(
    async (opts?: { refresh?: boolean }) => {
      await Promise.all([loadChart(opts), loadHealth(opts), loadKill(opts), loadEvents(opts)]);
    },
    [loadChart, loadHealth, loadKill, loadEvents],
  );

  useEffect(() => {
    // External reads: the loaders update state only after the API answers.
    void (async () => {
      await loadAll();
    })();
    const onRefresh = () => {
      void loadAll({ refresh: true });
      onRefreshBots();
    };
    window.addEventListener("phoenix:workspace-refresh", onRefresh);
    // The fleet cards are only useful while they are on screen: the poll is
    // cleared in a hidden window and catches up as soon as it is shown again.
    const stopPoll = followVisibility(
      () =>
        window.setInterval(() => {
          void loadAll({ refresh: true });
        }, 15_000),
      () => {
        void loadAll({ refresh: true });
      },
    );
    return () => {
      window.removeEventListener("phoenix:workspace-refresh", onRefresh);
      stopPoll();
    };
  }, [onRefreshBots, loadAll]);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const act = async (fn: () => Promise<void>, ok: string) => {
    try {
      await fn();
      flash(ok);
      setActionError(null);
      onRefreshBots();
      await loadAll();
    } catch (e) {
      setActionError(errMsg(e));
    }
  };

  const onMatch = async () => {
    const query = matchQuery.trim();
    if (!query) return;
    setMatchLoading(true);
    setMatchError(null);
    try {
      setMatches(await matchBots(query));
      setMatchSearched(true);
    } catch (e) {
      setMatchError(errMsg(e));
    } finally {
      setMatchLoading(false);
    }
  };

  const str = (v: unknown) => (typeof v === "string" ? v : "");

  const eventsCount = reads.events.loading || reads.events.error !== null ? null : events.length;
  const tabItems = [
    { id: "roster", label: TAB_LABELS.roster, count: props.bots.length },
    { id: "routing", label: TAB_LABELS.routing, count: null },
    { id: "health", label: TAB_LABELS.health, count: null },
    { id: "activity", label: TAB_LABELS.activity, count: eventsCount },
  ];

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = TAB_IDS.find((candidate) => candidate === id);
    if (next) setTab(next);
  };

  return (
    <div className="flex-1 overflow-y-auto px-4 sm:px-6 py-5 w-full">
      <div className="max-w-6xl mx-auto space-y-4">
        <PageHeader
          eyebrow="Team operations"
          title="Bots"
          description="Run the bot team like a manager: pause someone, move work between bots, find the best bot for a job, and review the audit trail."
          actions={
            <Btn variant="ghost" onClick={() => void loadAll()}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              items={tabItems}
              value={tab}
              onChange={selectTab}
              variant="underline"
              aria-label="Bot operations views"
            />
          }
        />

        {actionError && <ErrorBox message={actionError} onRetry={() => void loadAll()} />}
        {notice && <Notice message={notice} />}

        {/* Safety stays above the tabs: an emergency stop must never be one tab away. */}
        <section
          aria-label="Emergency stop"
          className={`rounded-2xl border p-4 ${killView.engaged ? "border-destructive bg-destructive/5" : "border-border/60 bg-card"}`}
        >
          <div className="flex items-center gap-2 flex-wrap">
            <OctagonAlert
              className={`size-4 ${killView.engaged ? "text-destructive" : "text-muted-foreground"}`}
            />
            <p className="text-xs font-semibold flex-1 min-w-40">{killView.heading}</p>
            <Badge tone={killView.tone}>{killView.badge}</Badge>
            {killView.note && (
              <p
                className={`text-xs w-full ${killView.engaged ? "text-destructive" : "text-muted-foreground"}`}
              >
                {killView.note}
              </p>
            )}
            {killView.engaged ? (
              <Btn
                onClick={() =>
                  void act(() => setKillSwitch(false, "Released from UI"), "Team resumed.")
                }
              >
                <Play className="size-3.5" /> Release stop
              </Btn>
            ) : (
              <Btn
                variant="danger"
                onClick={() =>
                  setConfirm({
                    title: "Halt the whole bot team right now?",
                    description: "Every bot stops taking work until the stop is released.",
                    confirmLabel: "Halt everything",
                    destructive: true,
                    run: () =>
                      act(() => setKillSwitch(true, "Emergency stop from UI"), "Team halted."),
                  })
                }
              >
                Halt everything
              </Btn>
            )}
          </div>
          {reads.kill.loading && (
            <div className="mt-2">
              <SkeletonList rows={1} />
            </div>
          )}
          {reads.kill.error && (
            <div className="mt-2">
              <ErrorBox
                message={`The emergency-stop state could not be read: ${reads.kill.error}`}
                onRetry={() => void loadKill()}
              />
            </div>
          )}
        </section>

        <SectionTabPanel
          label={TAB_LABELS.roster}
          active={tab === "roster"}
          className="space-y-3 focus-visible:outline-none"
        >
          <SettingsCard
            title={`Pause / resume (${props.bots.length})`}
            description="Stop one bot without halting the whole team, and resume it when it should take work again."
          >
            {props.bots.length === 0 ? (
              <div className="py-3">
                <EmptyState title="No bots" hint="Bot profiles load from the Bots tab." />
              </div>
            ) : (
              props.bots.map((b) => (
                <SettingsRow key={b.name} label={b.display_name || b.name}>
                  <div className="flex items-center gap-2">
                    <span className="text-base" aria-hidden="true">
                      {b.avatar || "🤖"}
                    </span>
                    <Badge
                      tone={
                        b.status === "active" ? "green" : b.status === "paused" ? "amber" : "gray"
                      }
                    >
                      {b.status ?? "status not reported"}
                    </Badge>
                    {b.status === "paused" ? (
                      <button
                        type="button"
                        onClick={() => void act(() => resumeBot(b.name), `${b.name} resumed.`)}
                        className="p-1.5 rounded-lg hover:bg-muted"
                        title={`Resume ${b.name}`}
                        aria-label={`Resume ${b.name}`}
                      >
                        <Play className="size-3.5" />
                      </button>
                    ) : (
                      <button
                        type="button"
                        onClick={() =>
                          setConfirm({
                            title: `Pause ${b.name}?`,
                            confirmLabel: "Pause",
                            run: () =>
                              act(() => pauseBot(b.name, "Paused from UI"), `${b.name} paused.`),
                          })
                        }
                        className="p-1.5 rounded-lg hover:bg-muted"
                        title={`Pause ${b.name}`}
                        aria-label={`Pause ${b.name}`}
                      >
                        <Pause className="size-3.5" />
                      </button>
                    )}
                  </div>
                </SettingsRow>
              ))
            )}
          </SettingsCard>
        </SectionTabPanel>

        <SectionTabPanel
          label={TAB_LABELS.routing}
          active={tab === "routing"}
          className="space-y-3 focus-visible:outline-none"
        >
          <SettingsCard
            title="Move work between bots"
            description="Hand an open task from one bot to another, with the objective attached."
          >
            <SettingsRow label="Task ID">
              <input
                value={handoff.task_id}
                onChange={(e) => setHandoff({ ...handoff, task_id: e.target.value })}
                placeholder="task-123"
                className={`${inputCls} w-56 max-w-full font-mono`}
              />
            </SettingsRow>
            <BotSelectRow
              label="From"
              value={handoff.from_bot}
              onChange={(from_bot) => setHandoff({ ...handoff, from_bot })}
              bots={props.bots}
            />
            <BotSelectRow
              label="To"
              value={handoff.to_bot}
              onChange={(to_bot) => setHandoff({ ...handoff, to_bot })}
              bots={props.bots}
            />
            <SettingsRow label="What needs doing?">
              <input
                value={handoff.objective}
                onChange={(e) => setHandoff({ ...handoff, objective: e.target.value })}
                placeholder="Finish the API tests…"
                className={`${inputCls} w-72 max-w-full`}
              />
            </SettingsRow>
            <div className="py-3">
              <Btn
                onClick={() =>
                  void act(
                    () =>
                      handoffTask({
                        task_id: handoff.task_id.trim(),
                        from_bot: handoff.from_bot,
                        to_bot: handoff.to_bot,
                        objective: handoff.objective.trim(),
                      }),
                    "Work handed over.",
                  )
                }
                disabled={
                  !handoff.task_id.trim() ||
                  !handoff.from_bot ||
                  !handoff.to_bot ||
                  !handoff.objective.trim()
                }
              >
                Hand over
              </Btn>
            </div>
          </SettingsCard>

          <SettingsCard
            title="Who's best for a job?"
            description="The server ranks bots by capability match."
          >
            <SettingsRow label="Describe the job">
              <div className="flex w-72 max-w-full gap-2">
                <input
                  value={matchQuery}
                  onChange={(e) => setMatchQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void onMatch();
                  }}
                  placeholder="Review a pull request for security issues…"
                  className={`${inputCls} min-w-0 flex-1`}
                />
                <Btn onClick={() => void onMatch()} disabled={!matchQuery.trim() || matchLoading}>
                  Find
                </Btn>
              </div>
            </SettingsRow>
            {matchLoading && (
              <div className="py-3">
                <SkeletonList rows={2} />
              </div>
            )}
            {matchError && (
              <div className="py-3">
                <ErrorBox message={matchError} onRetry={() => void onMatch()} />
              </div>
            )}
            {!matchLoading && !matchError && matchSearched && matches.length === 0 && (
              <div className="py-3">
                <EmptyState
                  title="No matching bots"
                  hint="The server ranked none for this description. Try describing the job more broadly."
                />
              </div>
            )}
            {matches.length > 0 && (
              <div className="py-3 space-y-1.5">
                {matches.slice(0, 5).map((m, i) => (
                  <div
                    key={str(m["bot"]) || str(m["name"]) || JSON.stringify(m)}
                    className="rounded-xl bg-muted/40 px-3 py-2 text-xs"
                  >
                    <span className="font-semibold">
                      #{i + 1} {str(m["bot"]) || str(m["name"]) || "candidate"}
                    </span>
                    {typeof m["score"] === "number" && (
                      <span className="font-mono text-muted-foreground">
                        {" "}
                        — score {m["score"].toFixed(2)}
                      </span>
                    )}
                    {str(m["reason"]) && (
                      <p className="text-muted-foreground mt-0.5">{str(m["reason"])}</p>
                    )}
                  </div>
                ))}
              </div>
            )}
          </SettingsCard>
        </SectionTabPanel>

        <SectionTabPanel
          label={TAB_LABELS.health}
          active={tab === "health"}
          className="space-y-3 focus-visible:outline-none"
        >
          <GatewayJsonCard
            title="Fleet health (server)"
            description="The Gateway's own fleet-health report, shown as it was sent."
            read={reads.health}
            value={health}
            emptyMessage="The Gateway reported no fleet health."
            errorPrefix="Fleet health could not be read"
            onRetry={() => void loadHealth()}
          />
          <GatewayJsonCard
            title="Organization chart (server)"
            description="Who is on the team and who reports to whom, as the Gateway sent it."
            read={reads.chart}
            value={chart}
            emptyMessage="The Gateway reported no organization chart."
            errorPrefix="Organization chart could not be read"
            onRetry={() => void loadChart()}
          />
        </SectionTabPanel>

        <SectionTabPanel
          label={TAB_LABELS.activity}
          active={tab === "activity"}
          className="space-y-3 focus-visible:outline-none"
        >
          <SettingsCard
            title={
              eventsCount === null ? "Recent team events" : `Recent team events (${eventsCount})`
            }
            description="The audit trail of team actions in the latest window."
          >
            <StateBoundary
              loading={reads.events.loading}
              error={
                reads.events.error === null
                  ? null
                  : `Team events could not be read: ${reads.events.error}`
              }
              empty={events.length === 0}
              emptyState={
                <p className="py-3 text-xs text-muted-foreground">No events recorded yet.</p>
              }
              skeleton={
                <div className="py-3">
                  <SkeletonList rows={3} />
                </div>
              }
              onRetry={() => void loadEvents()}
            >
              <div className="py-3 space-y-1.5 max-h-72 overflow-y-auto">
                {events.map((e) => (
                  <div
                    key={`${str(e["event_type"]) || str(e["type"])}-${str(e["created_at"])}-${str(e["summary"]) || str(e["description"])}`}
                    className="text-xs rounded-lg bg-muted/40 px-2.5 py-1.5 flex gap-2 flex-wrap"
                  >
                    <Badge tone="blue">{str(e["event_type"]) || str(e["type"]) || "event"}</Badge>
                    <span className="flex-1 min-w-40">
                      {str(e["summary"]) ||
                        str(e["description"]) ||
                        JSON.stringify(e).slice(0, 160)}
                    </span>
                    {str(e["created_at"]) && (
                      <span className="text-muted-foreground">
                        {new Date(str(e["created_at"])).toLocaleString()}
                      </span>
                    )}
                  </div>
                ))}
              </div>
            </StateBoundary>
          </SettingsCard>
        </SectionTabPanel>
      </div>

      <PendingActionDialog pending={confirm} onClose={() => setConfirm(null)} />
    </div>
  );
}
