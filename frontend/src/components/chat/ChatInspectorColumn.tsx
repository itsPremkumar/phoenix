"use client";

/**
 * The chat's right-hand inspector column, moved out of `ChatView` unchanged.
 *
 * One inspector, five tabs: the panels are exactly the surfaces the header
 * switcher and the two old asides rendered. It owns no data - every panel and
 * every piece of state is passed in - so the shell stays the single reader.
 */

import { Suspense } from "react";
import dynamic from "@/lib/dynamic";
import { ChatInspector, type ChatInspectorTab } from "./ChatInspector";
import { RegistrySection, SectionFallback } from "./WorkspaceSections";
import type { BotProfile } from "@/types/bots";
import type { Project } from "@/lib/projects";
import type { WorkspaceContent } from "@/lib/workspace-sheet";
import type { WorkspaceView } from "@/lib/workspace-view";
import type { InspectorTab } from "@/lib/project-hub";

// The agent-workspace sheet only mounts when its inspector tab is opened, so it
// stays its own chunk instead of riding in the chat shell's first paint.
const WorkspaceSheet = dynamic(
  () => import("@/components/WorkspaceSheet").then((m) => ({ default: m.WorkspaceSheet })),
  { loading: () => null },
);

// The project summary beside the transcript is interaction-only too: the
// inspector renders it only while the Conversation tab is open (and the
// inspector itself only when the surface is on screen). Its crew settings ride
// in the same chunk, so both stay out of the entry graph.
const ProjectDetailPanel = dynamic(
  () =>
    import("@/components/chat-shell/ProjectDetailPanel").then((m) => ({
      default: m.ProjectDetailPanel,
    })),
  { loading: () => null },
);

export interface ChatInspectorColumnProps {
  inspectorVisible: boolean;
  activeContextTab: ChatInspectorTab;
  selectInspectorTab: (tab: ChatInspectorTab) => void;
  closeInspector: () => void;
  activeProject: Project | null;
  activeBot: BotProfile | null;
  projects: Project[];
  setView: (next: WorkspaceView, explicit?: Readonly<Record<string, string>>) => void;
  openThread: (id: string) => void;
  activeProjectId: string | null;
  handleNewChat: (projectId?: string | null) => void;
  handlePickProject: (projectId: string | null) => Promise<void>;
  openProjectDetails: (projectId: string, tab?: InspectorTab) => void;
  activeThreadId: string | null;
  bots: BotProfile[];
  workspaceContent: WorkspaceContent;
  isLoading: boolean;
  closeWorkspace: () => void;
}

export function ChatInspectorColumn({
  inspectorVisible,
  activeContextTab,
  selectInspectorTab,
  closeInspector,
  activeProject,
  activeBot,
  projects,
  setView,
  openThread,
  activeProjectId,
  handleNewChat,
  handlePickProject,
  openProjectDetails,
  activeThreadId,
  bots,
  workspaceContent,
  isLoading,
  closeWorkspace,
}: ChatInspectorColumnProps) {
  return (
    <ChatInspector
      open={inspectorVisible}
      activeTab={activeContextTab}
      onTabChange={selectInspectorTab}
      onClose={closeInspector}
      badges={{ agent: workspaceContent.total }}
      panels={{
        conversation: (
          <aside data-lion-pet-keepout="" className="w-80 shrink-0 h-full hidden lg:block overflow-hidden">
            <ProjectDetailPanel
              project={activeProject}
              activeBot={activeBot}
              projects={projects}
              onOpenView={(target) => setView(target)}
              onOpenThread={(id) => openThread(id)}
              onNewConversationInProject={() => {
                handleNewChat(activeProjectId);
              }}
              onClose={closeInspector}
              onPickProject={(id) => void handlePickProject(id)}
              onNewProject={() => setView("projects")}
              onOpenProjectDetails={openProjectDetails}
            />
          </aside>
        ),
        files: (
          <Suspense fallback={<SectionFallback />}>
            <RegistrySection id="files" threadId={activeThreadId} />
          </Suspense>
        ),
        tasks: (
          <Suspense fallback={<SectionFallback />}>
            <RegistrySection
              id="kanban"
              bots={bots.map((b) => ({
                name: b.name,
                display_name: b.display_name || b.name,
                avatar: b.avatar,
              }))}
              onOpenProjectDetails={openProjectDetails}
            />
          </Suspense>
        ),
        knowledge: (
          <Suspense fallback={<SectionFallback />}>
            <RegistrySection id="memory" />
          </Suspense>
        ),
        agent: (
          <div className="flex h-full min-h-0 flex-col">
            <div className="flex items-center justify-between gap-2 border-b border-agent-line-subtle px-3 py-2">
              <span className="text-xs font-semibold text-agent-ink-primary">
                Agent workspace
              </span>
              <button
                type="button"
                onClick={() => setView("agents")}
                className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary motion-safe:transition-colors motion-reduce:transition-none"
              >
                Open Agents view
              </button>
            </div>
            <div className="min-h-0 flex-1">
              <WorkspaceSheet
                content={workspaceContent}
                live={isLoading}
                onClose={closeWorkspace}
              />
            </div>
          </div>
        ),
      }}
    />
  );
}
