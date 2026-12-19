"use client";

/**
 * The workspace section switch, moved out of `ChatView` unchanged.
 *
 * Every bespoke view branch and the registry-derived generic branch live here.
 * The final else is the chat column itself, which stays in the shell and is
 * passed as `children` - so this module decides *which* section renders without
 * owning any of their state.
 */

import type React from "react";
import { Suspense } from "react";
import dynamic from "@/lib/dynamic";
import {
  VIEW_REGISTRY,
  botDetailUrl,
  type WorkspaceView,
} from "@/lib/workspace-view";
import { SECTION_LOADERS } from "@/lib/workspace-registry";
import { SkeletonList } from "@/components/ui";
import type { BotProfile } from "@/types/bots";
import type { AIModel, Thread } from "@/types/chat";

import type { FeatureFlags } from "@/lib/workspace";
import { DEFAULT_EFFORT, reconcileEffortForModel, type EffortChoice } from "@/lib/reasoning-effort";
import type { InspectorTab } from "@/lib/project-hub";
import { fetchAvailableModels } from "@/lib/api";
import { errMsg } from "@/lib/http";

// Surfaces that only mount on demand: the bots gallery and the agent
// workspace. Each is its own chunk instead of riding in the chat shell's first
// paint.
const BotGallery = dynamic(
  () => import("@/components/bots/BotGallery").then((m) => ({ default: m.BotGallery })),
  { loading: () => null },
);
const AgentsWorkspace = dynamic(
  () =>
    import("@/components/agents/shell/AgentsWorkspace").then((m) => ({
      default: m.AgentsWorkspace,
    })),
  { loading: () => null },
);

// Sections load on demand so the first paint stays light. The loaders live
// in the section registry (lib/workspace-registry.ts, SECTION_LOADERS) and
// the view ids in lib/workspace-view.ts (VIEW_REGISTRY); this map derives one
// dynamic component per registry entry that has a loader. The two modules are
// split because sections import the view metadata: keeping the loaders there
// too made it a circular-import hub.
// Views whose sections take live props/state keep explicit render branches
// below and render through RegistrySection with their props; every other
// view renders through the same helper with no props (see the generic
// branch at the end of the render chain). The dead CompanyWorkspaceRoute
// dynamic const that used to sit here was defined but never rendered.
export const SECTION_COMPONENTS: Partial<Record<WorkspaceView, React.ComponentType>> = {};
for (const entry of VIEW_REGISTRY) {
  const load = SECTION_LOADERS[entry.id];
  if (load) {
    SECTION_COMPONENTS[entry.id] = dynamic(load, {
      loading: () => <SectionFallback />,
    });
  }
}

export function RegistrySection(props: { id: WorkspaceView } & Record<string, unknown>) {
  const { id, ...rest } = props;
  const Component = SECTION_COMPONENTS[id];
  return Component ? <Component {...rest} /> : null;
}

export function SectionFallback() {
  return (
    <div className="flex-1 overflow-y-auto px-4 sm:px-6 py-5 w-full">
      <div className="max-w-6xl mx-auto">
        <SkeletonList rows={4} />
      </div>
    </div>
  );
}

/** The company panels a `?panel=` deep link may name. */
export const COMPANY_PANELS = [
  "overview",
  "workforce",
  "work",
  "projects",
  "groups",
  "budget",
  "loop",
  "approvals",
] as const;

export type CompanyPanel = (typeof COMPANY_PANELS)[number];

export function isCompanyPanel(value: string | null): value is CompanyPanel {
  return value !== null && (COMPANY_PANELS as readonly string[]).includes(value);
}

export interface WorkspaceSectionsProps {
  renderChatColumn: () => React.ReactNode;
  view: WorkspaceView;
  setView: (next: WorkspaceView, explicit?: Readonly<Record<string, string>>) => void;
  bots: BotProfile[];
  botsTab: "profiles" | "ops";
  setBotsTab: React.Dispatch<React.SetStateAction<"profiles" | "ops">>;
  agentsWorkspaceV2: boolean;
  setAgentsWorkspaceMode: (enabled: boolean) => void;
  refreshBots: () => Promise<void>;
  openEmployeeBot: (handle: string) => void;
  activeBot: BotProfile | null;
  botsLoading: boolean;
  botsError: string | null;
  setInspectedBot: React.Dispatch<React.SetStateAction<BotProfile | null>>;
  handleChatWithBot: (bot: BotProfile) => void;
  activeThreadId: string | null;
  roomOpenRequest: { name: string; nonce: number } | null;
  setRoomOpenRequest: React.Dispatch<React.SetStateAction<{ name: string; nonce: number } | null>>;
  openProjectDetails: (projectId: string, tab?: InspectorTab) => void;
  handleViewChange: (nextView: WorkspaceView) => void;
  projectBoardRequest: { projectId: string; nonce: number } | null;
  setProjectBoardRequest: React.Dispatch<React.SetStateAction<{ projectId: string; nonce: number } | null>>;
  boardAssigneeRequest: { bot: string; nonce: number } | null;
  setBoardAssigneeRequest: React.Dispatch<React.SetStateAction<{ bot: string; nonce: number } | null>>;
  openProjectBoard: (projectId: string) => void;
  openRoomDetail: (name: string) => void;
  companyOpenRequest: {
    companyId: string;
    nonce: number;
    panel?: CompanyPanel;
  } | null;
  setCompanyOpenRequest: React.Dispatch<
    React.SetStateAction<{
      companyId: string;
      nonce: number;
      panel?: CompanyPanel;
    } | null>
  >;
  openThread: (id: string) => void;
  threads: Thread[];
  setFocusedProjectId: React.Dispatch<React.SetStateAction<string | null>>;
  projectDetailRequest: {
    projectId: string;
    nonce: number;
    tab?: InspectorTab | undefined;
  } | null;
  setProjectDetailRequest: React.Dispatch<
    React.SetStateAction<{
      projectId: string;
      nonce: number;
      tab?: InspectorTab | undefined;
    } | null>
  >;
  openCompany: (companyId: string, panel?: CompanyPanel) => void;
  reloadThreads: (selectId?: string) => Promise<void>;
  flash: (message: string) => void;
  initialRunId: string | null | undefined;
  features: FeatureFlags;
  focusedProjectId: string | null;
  settingsInitialTab: "general" | "models" | "connectivity" | "appearance" | "diagnostics";
  selectedModel: string;
  setSelectedModel: React.Dispatch<React.SetStateAction<string>>;
  setReasoningEffort: React.Dispatch<React.SetStateAction<EffortChoice>>;
  reasoningEffort: EffortChoice;
  models: AIModel[];
  persistComposerPreference: (
    previous: { model: string; effort: EffortChoice },
    payload: { selected_model: string; reasoning_effort: string | null },
  ) => Promise<void>;
  setModels: React.Dispatch<React.SetStateAction<AIModel[]>>;
}

export function WorkspaceSections({
  renderChatColumn,
  view,
  setView,
  bots,
  botsTab,
  setBotsTab,
  agentsWorkspaceV2,
  setAgentsWorkspaceMode,
  refreshBots,
  openEmployeeBot,
  activeBot,
  botsLoading,
  botsError,
  setInspectedBot,
  handleChatWithBot,
  activeThreadId,
  roomOpenRequest,
  setRoomOpenRequest,
  openProjectDetails,
  projectBoardRequest,
  setProjectBoardRequest,
  boardAssigneeRequest,
  setBoardAssigneeRequest,
  openProjectBoard,
  openRoomDetail,
  companyOpenRequest,
  setCompanyOpenRequest,
  openThread,
  threads,
  setFocusedProjectId,
  projectDetailRequest,
  setProjectDetailRequest,
  openCompany,
  reloadThreads,
  flash,
  initialRunId,
  features,
  focusedProjectId,
  settingsInitialTab,
  selectedModel,
  setSelectedModel,
  setReasoningEffort,
  reasoningEffort,
  models,
  persistComposerPreference,
  setModels,
}: WorkspaceSectionsProps) {
  return (
    <>
            {view === "overview" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="overview" onOpenView={setView} />
              </Suspense>
            ) : view === "bots" ? (
              <div className="shrink-0 px-4 sm:px-6 pt-3">
                <div className="max-w-6xl mx-auto flex items-center justify-between gap-2 flex-wrap">
                  <div className="flex gap-1 rounded-xl bg-muted/60 p-1 w-fit">
                    {(["profiles", "ops"] as const).map((t) => (
                      <button
                        key={t}
                        type="button"
                        onClick={() => setBotsTab(t)}
                        className={`px-3 py-1.5 rounded-lg text-[11px] font-semibold ${botsTab === t ? "bg-card shadow" : "text-muted-foreground hover:text-foreground"}`}
                      >
                        {t === "profiles"
                          ? `Profiles (${bots.length})`
                          : "Team ops"}
                      </button>
                    ))}
                  </div>
                  <button
                    type="button"
                    onClick={() => setAgentsWorkspaceMode(!agentsWorkspaceV2)}
                    className="px-3 py-1.5 rounded-lg text-[11px] font-semibold border border-border hover:bg-muted"
                  >
                    {agentsWorkspaceV2 ? "Classic Bot Mode" : "Agents workspace"}
                  </button>
                </div>
              </div>
            ) : null}

            {view === "bots" && botsTab === "ops" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="bots" bots={bots} onRefreshBots={refreshBots} />
              </Suspense>
            ) : view === "bots" ? (
              agentsWorkspaceV2 ? (
                <AgentsWorkspace
                  onSelectAgent={(agent) => openEmployeeBot(agent.name)}
                  onOpenAgentPage={(agent) => {
                    window.location.assign(botDetailUrl(agent.name));
                  }}
                  onUseClassic={() => setAgentsWorkspaceMode(false)}
                />
              ) : (
                <BotGallery
                  bots={bots}
                  activeBotName={activeBot?.name || null}
                  isLoading={botsLoading}
                  loadError={botsError}
                  onSelect={setInspectedBot}
                  onChat={handleChatWithBot}
                  onRefresh={() => {
                    void refreshBots().catch((error: unknown) =>
                      flash(`Could not refresh the agent roster. ${errMsg(error)}`),
                    );
                  }}
                />
              )
            ) : view === "messages" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="messages"
                  threadId={activeThreadId}
                  botNames={bots.map((b) => b.display_name || b.name)}
                  openRoomRequest={roomOpenRequest}
                  onOpenRoomRequestHandled={() => setRoomOpenRequest(null)}
                  onOpenProjectDetails={openProjectDetails}
                />
              </Suspense>
            ) : view === "kanban" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="kanban"
                  bots={bots.map((b) => ({
                    name: b.name,
                    display_name: b.display_name || b.name,
                    avatar: b.avatar,
                  }))}
                  onOpenProjectDetails={openProjectDetails}
                  openProjectRequest={projectBoardRequest}
                  onOpenProjectRequestHandled={() => setProjectBoardRequest(null)}
                  openAssigneeRequest={boardAssigneeRequest}
                  onOpenAssigneeRequestHandled={() => setBoardAssigneeRequest(null)}
                />
              </Suspense>
            ) : view === "company" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="company"
                  onOpenProjectDetails={openProjectDetails}
                  onOpenProjectBoard={openProjectBoard}
                  onOpenRoom={openRoomDetail}
                  onOpenEmployeeBot={openEmployeeBot}
                  bots={bots}
                  botsLoading={botsLoading}
                  botsError={botsError}
                  onOpenBots={() => setView("bots")}
                  onOpenCompanyWorkspace={(req: import("@/lib/workspace-api").CompanyWorkspaceNavigationRequest) => {
                    // The workspace panel's "Open Projects / Board / Messages"
                    // buttons used to do nothing because no caller supplied this
                    // callback. Navigate to the owning top-level view, carrying
                    // the concrete target when the request has one.
                    if (req.destination === "projects") {
                      setView("projects", req.projectId ? { project: req.projectId } : {});
                    } else if (req.destination === "kanban") {
                      setView("kanban", req.projectId ? { project: req.projectId } : {});
                    } else {
                      setView("messages", req.roomName ? { room: req.roomName } : {});
                    }
                  }}
                  openCompanyRequest={companyOpenRequest}
                  onOpenCompanyRequestHandled={() => setCompanyOpenRequest(null)}
                />
              </Suspense>
            ) : view === "runs" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="runs" threadId={activeThreadId} />
              </Suspense>
            ) : view === "run-inspector" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="run-inspector" threadId={activeThreadId} runId={initialRunId} />
              </Suspense>
            ) : view === "files" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="files" threadId={activeThreadId} />
              </Suspense>
            ) : view === "scheduled" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="scheduled" bots={bots} />
              </Suspense>
            ) : view === "subagents" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="subagents" threadId={activeThreadId} />
              </Suspense>
            ) : view === "execution-modes" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="execution-modes" onOpenView={(target: WorkspaceView) => setView(target)} />
              </Suspense>
            ) : view === "projects" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="projects"
                  onOpenThread={openThread}
                  threads={threads}
                  bots={bots.map((b) => ({
                    name: b.name,
                    display_name: b.display_name || b.name,
                  }))}
                  onOpenLiveProject={(projectId: string | null) => {
                    // The Workforce view owns its own project selection and otherwise
                    // defaults to the FIRST project, so switching views alone would land
                    // on a different project than the one the user just opened. Select
                    // it here, then switch.
                    setFocusedProjectId(projectId);
                    setView("workforce");
                  }}
                  openProjectRequest={projectDetailRequest}
                  onOpenProjectRequestHandled={() => setProjectDetailRequest(null)}
                  onOpenRoom={openRoomDetail}
                  onOpenProjectBoard={openProjectBoard}
                  onOpenCompany={openCompany}
                  onThreadsChanged={() => {
                    void reloadThreads().catch((error) =>
                      flash(`Could not refresh chat history. ${errMsg(error)}`),
                    );
                  }}
                />
              </Suspense>
            ) : view === "dashboard" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="dashboard" onOpenThread={openThread} />
              </Suspense>
            ) : view === "agents" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="agents" enabled={features.agentsApi} />
              </Suspense>
            ) : view === "team" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="team"
                  threadId={activeThreadId}
                  mcpTasksAvailable={features.mcpTasks}
                />
              </Suspense>
            ) : view === "workforce" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="workforce"
                  bots={bots.map((b) => ({
                    name: b.name,
                    display_name: b.display_name || b.name,
                  }))}
                  focusedProjectId={focusedProjectId}
                  onOpenProjectDetails={openProjectDetails}
                />
              </Suspense>
            ) : view === "system" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="system"
                  threadId={activeThreadId}
                  browserActive={features.browserControl}
                />
              </Suspense>
            ) : view === "settings" ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id="settings"
                  initialTab={settingsInitialTab}
                  currentModel={selectedModel}
                  onModelChange={(m: string) => {
                    const previous = { model: selectedModel, effort: reasoningEffort };
                    setSelectedModel((current) => {
                      const next = m;
                      if (next !== current) {
                        setReasoningEffort((effort) =>
                          reconcileEffortForModel(
                            effort,
                            models.find((x) => x.id === next) ?? null,
                          ),
                        );
                      }
                      return next;
                    });
                    void persistComposerPreference(previous, {
                      selected_model: m,
                      reasoning_effort: reasoningEffort === DEFAULT_EFFORT ? null : reasoningEffort,
                    });
                  }}
                  onModelsUpdated={async () => {
                    const mList = await fetchAvailableModels();
                    setModels(mList);
                  }}
                  onOpenView={(v: WorkspaceView) => setView(v)}
                />
              </Suspense>
              /* Generic registry views: no bespoke branch above (their section
                 takes no props), so the registry-derived component renders
                 here. Overview is excluded because its bespoke branch is in
                 the first chain above — without the guard this chain would
                 render it a second time, without its onOpenView prop. */
            ) : view !== "overview" && SECTION_COMPONENTS[view] ? (
              <Suspense fallback={<SectionFallback />}>
                <RegistrySection id={view} />
              </Suspense>
            ) : (
              /* Not gated on the view id on purpose.
               *
               * This branch also holds the right-hand Project Inspector drawer,
               * which is workspace-level and must stay reachable from every view,
               * so the chat-only parts are gated individually below rather than by
               * closing this whole branch on `view === "chat"`. */
              /* The BOX is sized by the same four conditions its children are.
               *
               * Gating the chat column stopped it *drawing* in a view that had
               * already rendered its own section — but the row it lives in kept
               * `flex-1` regardless, so an empty instance still claimed half of
               * `<main>`. Measured on War Room at a 674px viewport: header 179px,
               * the section 240px, this branch 200px holding ZERO children, and
               * the panel it squeezed wanted 1750px of content. The result was a
               * board scrolled inside a letterbox with a blank block under it that
               * a reader could not account for.
               *
               * `null` in the chain below means "nothing to show", so the row must
               * not be shown either — a box competing for the screen on the
               * strength of content it declined to render. All four branches are
               * restated here rather than derived, because the children are a
               * ternary chain and React cannot ask it what it returned; adding a
               * fifth branch means adding it here too, and the empty-panel
               * regression is loud (a blank block returns) rather than silent.
               *
               * The three context panels are skipped inside the chat view: the
               * inspector owns them there, beside the transcript, and swapping
               * the chat column out for one of them was the old tab row's
               * behaviour. Outside chat they keep their old role. */
              renderChatColumn()
            )}
    </>
  );
}
