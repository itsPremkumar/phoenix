"use client";
import { Pause, Play, RefreshCw, Trash2 } from "lucide-react";

import { useCallback, useEffect, useId, useState } from "react";
import { PageHeader, SettingsCard, SettingsRow, StateBoundary } from "@/components/patterns";
import { PendingActionDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { AuditLogPanel } from "@/components/sections/AuditLogPanel";
import { SystemMonitorSection } from "@/components/sections/SystemMonitorSection";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  inputCls,
  NOT_REPORTED,
  Notice,
  SkeletonList,
} from "@/components/ui";
import {
  commandCategories,
  executeCommand,
  listCommands,
  type SlashCommand,
  searchCommands,
} from "@/lib/commands";
import { errMsg } from "@/lib/http";
import {
  addMcpServer,
  deleteMcpServer,
  fetchMcpConfig,
  type McpServer,
  resetMcpCache,
  setMcpServerEnabled,
} from "@/lib/mcp";
import { dispatchPlan, evaluatePlan, navigateBrowser } from "@/lib/plan";
import { type Probe, probeAll } from "@/lib/system";
import { useNoticeTimer } from "@/lib/use-notice";
import { followVisibility } from "@/lib/visibility";
import { buildSectionTabItems, selectSectionTab } from "./section-helpers";
import { SectionPageTabs, SectionTabPanel } from "./section-tabs";

/** The page's real domains: the tab strip and each panel's name read this one table. */
type SystemTab = "status" | "host" | "audit" | "commands" | "connections" | "tools";

const SYSTEM_TABS: ReadonlyArray<{ id: SystemTab; label: string }> = [
  { id: "status", label: "Status" },
  { id: "host", label: "Host" },
  { id: "audit", label: "Audit" },
  { id: "commands", label: "Commands" },
  { id: "connections", label: "Connections" },
  { id: "tools", label: "Tools" },
];

export function SystemSection(props: { threadId: string | null; browserActive: boolean | null }) {
  const [tab, setTab] = useState<SystemTab>("status");
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();

  // One read, one state: a failed probe must not replace a command result, and
  // a failed app-connection read must not hide the host monitor.
  const [probes, setProbes] = useState<Probe[]>([]);
  const [probing, setProbing] = useState(true);
  const [probeError, setProbeError] = useState<string | null>(null);

  const [commands, setCommands] = useState<SlashCommand[]>([]);
  const [categories, setCategories] = useState<Array<{ name: string; count: number }>>([]);
  const [commandsLoading, setCommandsLoading] = useState(true);
  const [commandsError, setCommandsError] = useState<string | null>(null);

  const [servers, setServers] = useState<McpServer[]>([]);
  const [serversLoading, setServersLoading] = useState(true);
  const [serversError, setServersError] = useState<string | null>(null);

  const [auto, setAuto] = useState(false);
  // Failures of a one-off action (running a shortcut, planning, navigating)
  // stay page-level: they are not the state of any read above.
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [cmdSearch, setCmdSearch] = useState("");
  const [cmdResult, setCmdResult] = useState<string | null>(null);

  const [newServer, setNewServer] = useState({ name: "", command: "", args: "" });

  const [planPrompt, setPlanPrompt] = useState("");
  const [planResult, setPlanResult] = useState<string | null>(null);
  const [planBusy, setPlanBusy] = useState(false);
  const [browserUrl, setBrowserUrl] = useState("");
  const [browserOut, setBrowserOut] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<{
    title: string;
    description?: string;
    confirmLabel: string;
    destructive?: boolean;
    run: () => Promise<void>;
  } | null>(null);

  const refreshProbes = useCallback(async () => {
    setProbing(true);
    setProbeError(null);
    try {
      setProbes(await probeAll());
    } catch (e) {
      setProbeError(errMsg(e));
    } finally {
      setProbing(false);
    }
  }, []);

  const refreshCommands = useCallback(async () => {
    setCommandsLoading(true);
    setCommandsError(null);
    try {
      const [cmds, cats] = await Promise.all([listCommands(), commandCategories()]);
      setCommands(cmds);
      setCategories(cats);
    } catch (e) {
      setCommandsError(errMsg(e));
    } finally {
      setCommandsLoading(false);
    }
  }, []);

  const refreshServers = useCallback(async () => {
    setServersLoading(true);
    setServersError(null);
    try {
      setServers(await fetchMcpConfig());
    } catch (e) {
      setServersError(errMsg(e));
    } finally {
      setServersLoading(false);
    }
  }, []);

  const refreshAll = useCallback(() => {
    void refreshProbes();
    void refreshCommands();
    void refreshServers();
  }, [refreshProbes, refreshCommands, refreshServers]);

  useEffect(() => {
    // External reads: the refreshers update state only after the API answers.
    void (async () => {
      refreshAll();
    })();
  }, [refreshAll]);

  useEffect(() => {
    if (!auto) return;
    // Auto-refresh is only useful on screen: the poll is cleared in a hidden
    // window and catches up when it is shown again.
    return followVisibility(
      () =>
        window.setInterval(() => {
          void refreshProbes();
        }, 15000),
      () => {
        void refreshProbes();
      },
    );
  }, [auto, refreshProbes]);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const selectTab = (id: string) => selectSectionTab(SYSTEM_TABS, id, setTab);

  const onSearchCmds = async (q: string) => {
    setCmdSearch(q);
    setCommandsError(null);
    try {
      setCommands(q.trim() ? await searchCommands(q.trim()) : await listCommands());
    } catch (e) {
      setCommandsError(errMsg(e));
    }
  };

  const onRunCmd = async (name: string) => {
    setActionError(null);
    try {
      const out = await executeCommand(
        name.startsWith("/") ? name : `/${name}`,
        props.threadId ? { thread_id: props.threadId } : undefined,
      );
      setCmdResult(out);
    } catch (e) {
      setActionError(errMsg(e));
    }
  };

  const onAddServer = async () => {
    if (!newServer.name.trim() || !newServer.command.trim()) {
      setActionError("Name the connection and give the program to run (e.g. npx).");
      return;
    }
    try {
      await addMcpServer(
        newServer.name.trim(),
        newServer.command.trim(),
        newServer.args.split(/\s+/).filter(Boolean),
      );
      setNewServer({ name: "", command: "", args: "" });
      flash("Connection added — tools reload automatically.");
      await refreshServers();
    } catch (e) {
      setServersError(errMsg(e));
    }
  };

  const onToggleServer = async (server: McpServer) => {
    try {
      await setMcpServerEnabled(server.name, !server.enabled);
      await refreshServers();
    } catch (e) {
      setServersError(errMsg(e));
    }
  };

  const onReloadTools = async () => {
    try {
      flash(await resetMcpCache());
    } catch (e) {
      setServersError(errMsg(e));
    }
  };

  const onPlan = async (dispatch: boolean) => {
    if (planPrompt.trim().length < 2) {
      setActionError("Describe the goal first (2+ characters).");
      return;
    }
    setPlanBusy(true);
    setActionError(null);
    try {
      const r = dispatch
        ? await dispatchPlan(planPrompt.trim())
        : await evaluatePlan(planPrompt.trim());
      setPlanResult(JSON.stringify(r, null, 2).slice(0, 8000));
      if (dispatch) flash("Plan dispatched to the execution subsystems.");
    } catch (e) {
      setActionError(errMsg(e));
    } finally {
      setPlanBusy(false);
    }
  };

  const onNavigate = async () => {
    setActionError(null);
    if (props.browserActive !== true) {
      setActionError(
        "Browser control is unavailable. Enable tools.browser and the browser toolset, then restart the Gateway.",
      );
      return;
    }
    if (!props.threadId) {
      setActionError("Open or start a chat first — the browser belongs to a conversation.");
      return;
    }
    if (!browserUrl.trim()) return;
    try {
      const r = await navigateBrowser(props.threadId, browserUrl.trim());
      setBrowserOut(JSON.stringify(r, null, 2).slice(0, 3000));
    } catch (e) {
      setActionError(errMsg(e));
    }
  };

  const online = probes.filter((p) => p.ok === true).length;

  /* A ratio appears only when its read answered. 0/0 is not information: it
     would read as "nothing is ready" when nothing was ever probed. */
  const capabilitySummary =
    probes.length === 0
      ? probing
        ? "checking…"
        : probeError
          ? `status ${NOT_REPORTED}`
          : "none to probe"
      : `${online}/${probes.length} ready`;

  // Why the Open button cannot act, in the operator's words. The accessible
  // name must start with the visible word "Open" so it never contradicts the
  // label; a disabled button with no reason is the defect this prevents.
  const openBlockedReason: string | null =
    props.browserActive !== true
      ? "browser control is unavailable in the active Gateway configuration"
      : !props.threadId
        ? "a chat must be open first - the browser belongs to a conversation"
        : !browserUrl.trim()
          ? "a URL must be entered first"
          : null;

  /* A count appears only when its read actually answered: an absent list is not
     a count of zero, and a stale count beside a failed read is not one either. */
  const tabCounts: Record<SystemTab, number | null> = {
    status: probes.length > 0 ? online : null,
    host: null,
    audit: null,
    commands: commandsLoading || commandsError !== null ? null : commands.length,
    connections: serversLoading || serversError !== null ? null : servers.length,
    tools: null,
  };
  const tabItems = buildSectionTabItems(SYSTEM_TABS, tabCounts);

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="System"
          description="Everything the server can do, checked live: green means ready, and the rest of the app lights up automatically from the same checks."
          actions={
            <>
              <Btn
                variant={auto ? "primary" : "ghost"}
                onClick={() => setAuto((v) => !v)}
                ariaLabel={`Live ${auto ? "on" : "off"}: re-check every 15 seconds`}
              >
                {auto ? <Pause className="size-3.5" /> : <Play className="size-3.5" />} Live{" "}
                {auto ? "on" : "off"}
              </Btn>
              <Btn variant="ghost" onClick={refreshAll}>
                <RefreshCw className="size-3.5" /> Check now
              </Btn>
            </>
          }
          tabs={
            <SectionPageTabs
              baseId={tabsBaseId}
              ariaLabel="System domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
            />
          }
        />

        {actionError && <ErrorBox message={actionError} />}
        {notice && <Notice message={notice} />}

        {/* ── Status ───────────────────────────────────────────────────── */}
        <SectionTabPanel id="status" active={tab === "status"} baseId={tabsBaseId}>
          <SettingsCard title={`Live capabilities (${capabilitySummary})`}>
            <div className="space-y-3 py-3">
              {probing && (
                <p className="text-xs text-agent-ink-secondary animate-pulse">checking…</p>
              )}
              {probeError && probes.length > 0 && (
                <ErrorBox message={probeError} onRetry={() => void refreshProbes()} />
              )}
              <StateBoundary
                loading={probing && probes.length === 0}
                error={probes.length === 0 ? probeError : null}
                onRetry={() => void refreshProbes()}
                skeleton={<SkeletonList rows={3} />}
                empty={!probing && probes.length === 0 && probeError === null}
                emptyState={
                  <EmptyState
                    title="No capabilities reported"
                    hint="The Gateway returned no probe rows."
                  />
                }
              >
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                  {probes.map((p) => (
                    <div
                      key={p.key}
                      className="flex items-start gap-2.5 rounded-xl bg-agent-surface-raised px-3 py-2.5"
                      title={`${p.ms}ms`}
                    >
                      {/* A probe that never answered is drawn neutral, not as
                          an offline verdict - the server never said offline. */}
                      <span
                        className={`mt-1 size-2.5 rounded-full shrink-0 ${p.ok === null ? "bg-muted-foreground" : p.ok ? "bg-agent-status-online" : "bg-agent-status-error"}`}
                      />
                      <div className="min-w-0">
                        <p className="text-xs font-semibold text-agent-ink-primary">{p.label}</p>
                        <p className="text-xs text-agent-ink-secondary">{p.blurb}</p>
                        <p
                          className={`text-xs font-mono mt-0.5 break-words ${p.ok ? "text-agent-status-online" : "text-agent-ink-secondary"}`}
                        >
                          {p.detail}
                        </p>
                      </div>
                    </div>
                  ))}
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Host ─────────────────────────────────────────────────────── */}
        <SectionTabPanel id="host" active={tab === "host"} baseId={tabsBaseId}>
          {/* Host resources — continuous backend monitor, RAM first. */}
          <div className="rounded-2xl border border-agent-line-subtle bg-agent-surface-panel p-4">
            <SystemMonitorSection />
          </div>
        </SectionTabPanel>

        {/* ── Audit ────────────────────────────────────────────────────── */}
        <SectionTabPanel id="audit" active={tab === "audit"} baseId={tabsBaseId}>
          {/* Audit trail — the append-only record behind every run, tool and message. */}
          <AuditLogPanel />
        </SectionTabPanel>

        {/* ── Commands ─────────────────────────────────────────────────── */}
        <SectionTabPanel id="commands" active={tab === "commands"} baseId={tabsBaseId}>
          <SettingsCard
            title={`Shortcut commands (${commandsLoading || commandsError ? NOT_REPORTED : commands.length})`}
            description="Type /help in chat, or run one here. Shortcuts do multi-step chores in one tap."
          >
            <div className="py-3">
              <input
                value={cmdSearch}
                onChange={(e) => void onSearchCmds(e.target.value)}
                placeholder="Search shortcuts… e.g. goal, swarm, plan"
                className={inputCls}
                aria-label="Search shortcut commands"
              />
            </div>
            {categories.length > 0 && (
              <div className="flex gap-1.5 flex-wrap py-3">
                {categories.slice(0, 12).map((c) => (
                  <Badge key={c.name} tone="gray">
                    {c.name} ({c.count})
                  </Badge>
                ))}
              </div>
            )}
            <div className="py-3">
              <StateBoundary
                loading={commandsLoading}
                error={commandsError}
                onRetry={() => void refreshCommands()}
                skeleton={<SkeletonList rows={3} />}
                empty={commands.length === 0}
                emptyState={
                  cmdSearch.trim() ? (
                    <EmptyState
                      title="No shortcuts match this search"
                      hint={`Nothing matched “${cmdSearch.trim()}”.`}
                    />
                  ) : (
                    <EmptyState
                      title="No shortcuts found"
                      hint="The server did not return any commands."
                    />
                  )
                }
              >
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5 max-h-64 overflow-y-auto">
                  {commands.slice(0, 40).map((c) => (
                    <button
                      key={c.name}
                      type="button"
                      onClick={() => void onRunCmd(c.name)}
                      className="text-left rounded-xl bg-agent-surface-raised hover:bg-agent-surface-overlay px-3 py-2 transition-colors"
                      aria-label={`${c.name}: ${c.usage || c.description}`}
                    >
                      <span className="text-xs font-mono font-semibold text-agent-accent-1">
                        /{c.name}
                      </span>
                      <span className="text-xs text-agent-ink-secondary">
                        {" "}
                        — {c.description || `description ${NOT_REPORTED}`}
                      </span>
                    </button>
                  ))}
                </div>
                {commands.length > 40 && (
                  <p className="pt-2 text-xs text-agent-ink-tertiary">
                    Showing the first 40 of {commands.length} shortcuts. Search above to narrow the
                    list.
                  </p>
                )}
              </StateBoundary>
            </div>
            {cmdResult && (
              <div className="py-3">
                <p className="text-xs font-semibold mb-1 text-agent-ink-primary">Result</p>
                <pre className="text-xs font-mono whitespace-pre-wrap max-h-64 overflow-y-auto rounded-xl bg-agent-surface-raised p-3">
                  {cmdResult}
                </pre>
              </div>
            )}
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Connections ─────────────────────────────────────────────── */}
        <SectionTabPanel id="connections" active={tab === "connections"} baseId={tabsBaseId}>
          <SettingsCard
            title={`App connections (${serversLoading || serversError ? NOT_REPORTED : servers.length})`}
            description="Connect external apps (search, docs, dev tools…) so the agent can use them. Needs admin rights."
            footer={
              <div className="flex items-center gap-2 flex-wrap">
                <Btn variant="ghost" onClick={() => void onReloadTools()}>
                  Reload tools
                </Btn>
                <Btn onClick={() => void onAddServer()}>Add connection</Btn>
              </div>
            }
          >
            <div className="py-3">
              {serversError && servers.length > 0 && (
                <ErrorBox message={serversError} onRetry={() => void refreshServers()} />
              )}
              <StateBoundary
                loading={serversLoading && servers.length === 0}
                error={servers.length === 0 ? serversError : null}
                onRetry={() => void refreshServers()}
                skeleton={<SkeletonList rows={2} />}
                empty={!serversLoading && serversError === null && servers.length === 0}
                emptyState={
                  <EmptyState
                    title="No apps connected"
                    hint="Add one below — e.g. name “search”, program “npx”, arguments “-y my-search-server”."
                  />
                }
              >
                <div className="divide-y divide-agent-line-subtle">
                  {servers.map((s) => (
                    <SettingsRow
                      key={s.name}
                      label={s.name}
                      {...(s.command ? { description: s.command } : {})}
                    >
                      <div className="flex items-center gap-2">
                        <Badge tone={s.enabled ? "green" : "gray"}>
                          {s.enabled ? "on" : "off"}
                        </Badge>
                        <button
                          type="button"
                          role="switch"
                          aria-checked={s.enabled}
                          aria-label={`Turn ${s.name} ${s.enabled ? "off" : "on"}`}
                          onClick={() => void onToggleServer(s)}
                          className={`relative w-10 h-6 rounded-full transition-colors shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas ${s.enabled ? "bg-primary" : "bg-muted"}`}
                        >
                          <span
                            className={`absolute top-0.5 size-5 rounded-full bg-white shadow transition-all ${s.enabled ? "left-[18px]" : "left-0.5"}`}
                          />
                        </button>
                        <button
                          type="button"
                          onClick={() =>
                            setConfirming({
                              title: `Remove connection "${s.name}"?`,
                              confirmLabel: "Remove",
                              destructive: true,
                              run: async () => {
                                try {
                                  await deleteMcpServer(s.name);
                                  await refreshServers();
                                } catch (e) {
                                  setServersError(errMsg(e));
                                }
                              },
                            })
                          }
                          className="p-1.5 rounded-lg hover:bg-agent-surface-raised text-agent-ink-secondary hover:text-agent-status-error"
                          aria-label={`Remove ${s.name}`}
                        >
                          <Trash2 className="size-3.5" />
                        </button>
                      </div>
                    </SettingsRow>
                  ))}
                </div>
              </StateBoundary>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2 py-3">
              <Field label="Name">
                <input
                  value={newServer.name}
                  onChange={(e) => setNewServer({ ...newServer, name: e.target.value })}
                  placeholder="search"
                  className={`${inputCls} font-mono`}
                />
              </Field>
              <Field label="Program">
                <input
                  value={newServer.command}
                  onChange={(e) => setNewServer({ ...newServer, command: e.target.value })}
                  placeholder="npx"
                  className={`${inputCls} font-mono`}
                />
              </Field>
              <Field label="Arguments">
                <input
                  value={newServer.args}
                  onChange={(e) => setNewServer({ ...newServer, args: e.target.value })}
                  onKeyDown={(e) => e.key === "Enter" && void onAddServer()}
                  placeholder="-y my-server"
                  className={`${inputCls} font-mono`}
                />
              </Field>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Tools ────────────────────────────────────────────────────── */}
        <SectionTabPanel id="tools" active={tab === "tools"} baseId={tabsBaseId}>
          {/* Strategic planner */}
          <SettingsCard
            title="Strategic planner"
            description="Describe a big goal — the server reviews it across 8 dimensions (team, risks, models…) and optionally launches the work itself (admin)."
          >
            <div className="space-y-2.5 py-3">
              <Field label="Big goal">
                <div className="flex gap-2">
                  <input
                    value={planPrompt}
                    onChange={(e) => setPlanPrompt(e.target.value)}
                    placeholder="Launch a customer feedback system…"
                    className={inputCls}
                  />
                  <Btn
                    variant="ghost"
                    onClick={() => void onPlan(false)}
                    disabled={planBusy || planPrompt.trim().length < 2}
                  >
                    Review
                  </Btn>
                  <Btn
                    onClick={() =>
                      setConfirming({
                        title: "Launch this plan for real across the execution systems?",
                        confirmLabel: "Launch",
                        run: () => onPlan(true),
                      })
                    }
                    disabled={planBusy || planPrompt.trim().length < 2}
                  >
                    Review + launch
                  </Btn>
                </div>
              </Field>
              {planBusy && (
                <p className="text-xs text-agent-ink-secondary animate-pulse">
                  Thinking across 8 dimensions…
                </p>
              )}
              {planResult && (
                <pre className="text-xs font-mono whitespace-pre-wrap max-h-80 overflow-y-auto rounded-xl bg-agent-surface-raised p-3">
                  {planResult}
                </pre>
              )}
            </div>
          </SettingsCard>

          {/* Live browser */}
          <SettingsCard
            title="Live browser"
            description="Point the agent's browser tab at a page. Full remote control streams over websocket (see server docs)."
          >
            <div className="space-y-2.5 py-3">
              {/* Tri-state: a failed `/features` read is `null`, which must not be
              reported as "the browser capability is off" — the server never said
              that. */}
              {props.browserActive === null ? (
                <Badge tone="amber" title="The Gateway did not report this capability.">
                  browser capability not reported
                </Badge>
              ) : (
                !props.browserActive && <Badge tone="amber">needs browser capability</Badge>
              )}
              {props.browserActive === false && (
                <p className="text-xs text-agent-ink-secondary">
                  Enable <code className="font-mono">tools.browser = true</code> and include the
                  browser toolset in the Gateway configuration, then restart the Gateway.
                </p>
              )}
              <Field label="Open URL in agent browser">
                <div className="flex gap-2">
                  <input
                    value={browserUrl}
                    onChange={(e) => setBrowserUrl(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && void onNavigate()}
                    placeholder="https://example.com"
                    className={`${inputCls} font-mono`}
                  />
                  <Btn
                    onClick={() => void onNavigate()}
                    disabled={!browserUrl.trim() || !props.threadId || props.browserActive !== true}
                    ariaLabel={
                      openBlockedReason === null ? undefined : `Open: ${openBlockedReason}.`
                    }
                  >
                    Open
                  </Btn>
                </div>
              </Field>
              {browserOut && (
                <pre className="text-xs font-mono whitespace-pre-wrap max-h-48 overflow-y-auto rounded-xl bg-agent-surface-raised p-3">
                  {browserOut}
                </pre>
              )}
            </div>
          </SettingsCard>
        </SectionTabPanel>

        <PendingActionDialog pending={confirming} onClose={() => setConfirming(null)} />
      </div>
    </div>
  );
}
