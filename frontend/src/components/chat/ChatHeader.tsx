"use client";

/**
 * The chat header: identity, project, status and actions - and nothing else.
 *
 * It is the identity half of the old `ProjectContextHeader`, which also owned
 * the Conversation/Files/Tasks/Knowledge/Agent tab row. That row now lives in
 * `ChatInspector`, so the header cannot switch the main column any more; it
 * keeps the agent menu, breadcrumb, inspector toggle and new-conversation
 * action. Project scope is selected beside the message field where the choice
 * is visible for every new chat.
 *
 * The markup follows `ProjectContextHeader` deliberately: the same identity
 * tile, presence line, breadcrumb and menus, so this is a move of the header's
 * responsibilities rather than a second, differently-behaving header. It keeps
 * `data-shell="project-context"` and the companion keep-out attribute the lion
 * pet measures.
 */

import {
  ChevronRight,
  ChevronDown,
  FolderOpen,
  MessageSquare,
  Plus,
  Code2,
  PanelRight,
} from "lucide-react";
import { type BotProfile, botDisplayName, botInitials } from "@/types/bots";
import { DEFAULT_AGENT_AVATAR, DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import type { Project } from "@/lib/projects";
import type { WorkspaceView } from "@/lib/workspace-view";
import { botPresence, conversationTitle, projectStatusText } from "@/lib/chat-shell";
import { BotGlyph, LeadGlyph, PresenceLine } from "@/components/chat-shell/Honest";
import { BotDropdownMenu } from "@/components/chat-shell/BotDropdownMenu";
import type { Thread } from "@/types/chat";

export interface ChatHeaderProps {
  bot: BotProfile | null;
  bots: BotProfile[];
  project: Project | null;
  /** True when a project is selected but its name could not be resolved. */
  projectKnown: boolean;
  thread: Thread | null;
  onSelectBot: (bot: BotProfile | null) => void;
  onNewConversation: (projectId: string | null) => void;
  onNewProject?: () => void;
  onOpenView: (view: WorkspaceView) => void;
  onToggleInspector?: () => void;
  inspectorOpen?: boolean;
  /**
   * Content waiting behind the toggle. The workspace effect selects the Agent
   * tab when a turn produces files/commands/pages/artifacts, but below `xl` the
   * inspector is the modal sheet and must not open itself; this count is how
   * the reader sees that something is waiting.
   */
  inspectorBadge?: number | null;
}

export function ChatHeader(props: ChatHeaderProps) {
  const {
    bot,
    bots,
    project,
    projectKnown,
    thread,
    onSelectBot,
    onNewConversation,
    onNewProject,
    onOpenView,
    onToggleInspector,
    inspectorOpen = false,
    inspectorBadge = null,
  } = props;

  const presence = bot
    ? botPresence(bot)
    : { state: "unrecorded" as const, label: `${DEFAULT_AGENT_NAME} auto-routes`, raw: null };
  const title = conversationTitle(thread);

  return (
    <div
      className="shrink-0 select-none border-b border-border/70 bg-card/75 backdrop-blur-sm"
      data-shell="project-context"
      data-lion-pet-keepout=""
    >
      {/* ΓöÇΓöÇ Top row: agent identity and conversation actions ΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇ */}
      <div className="mx-auto flex w-full max-w-4xl flex-wrap items-center justify-between gap-2 px-3 pb-2 pt-3 sm:gap-4">
        <BotDropdownMenu
          bots={bots}
          activeBot={bot}
          onSelectBot={onSelectBot}
          onNewConversation={() => onNewConversation(project?.id ?? null)}
          onNewProject={onNewProject || (() => onOpenView("projects"))}
          onViewConversations={() => {}}
          onViewProjects={() => onOpenView("projects")}
          onOpenSettings={() => onOpenView("bots")}
          onOpenView={onOpenView}
        >
          <div className="group flex min-w-0 max-w-full cursor-pointer items-center gap-3 rounded-2xl p-1.5 motion-safe:transition-colors motion-reduce:transition-none hover:bg-muted/50">
            <div className="flex size-11 shrink-0 items-center justify-center rounded-2xl border border-primary/15 bg-primary/8 text-sm font-bold text-primary elev-1">
              {bot?.avatar ? (
                <span className="text-base">{bot.avatar}</span>
              ) : bot ? (
                <Code2 className="size-5 text-primary" />
              ) : (
                /* The default agent's own face, sized to sit inside the 40px
                   tile the way an emoji avatar does. Decorative - the name and
                   role sit beside it. */
                <img
                  src={DEFAULT_AGENT_AVATAR}
                  alt=""
                  className="size-11 rounded-2xl object-cover ring-1 ring-agent-line-subtle"
                />
              )}
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <span className="font-semibold text-sm text-foreground truncate">
                  {bot ? botDisplayName(bot) : DEFAULT_AGENT_NAME}
                </span>
                <ChevronDown className="size-3 text-muted-foreground group-hover:text-foreground motion-safe:transition-transform motion-reduce:transition-none" />
                <span className="shrink-0">
                  <PresenceLine view={presence} className="text-xs font-medium" />
                </span>
              </div>
              <p className="text-xs text-muted-foreground truncate">
                {bot?.role || (bot ? "Autonomous Specialist" : "Orchestrator & Lead Planner")}
              </p>
            </div>
          </div>
        </BotDropdownMenu>

        {/* Conversation actions */}
        <div className="ml-auto flex max-w-full shrink-0 items-center gap-0.5 sm:gap-2">
          {/* Toggle the one inspector. Always offered: the inspector holds the
              conversation, files, tasks, knowledge and agent panels even when
              no project is selected, so gating it on `project` would hide the
              only route to them. */}
          {onToggleInspector && (
            <button
              type="button"
              data-inspector-toggle=""
              onClick={onToggleInspector}
              aria-expanded={inspectorOpen}
              aria-keyshortcuts="Control+I"
              aria-label="Toggle the chat inspector"
              title="Toggle the chat inspector (Ctrl+I)"
              className={`flex items-center gap-1.5 px-1.5 py-1.5 rounded-xl border text-xs font-medium motion-safe:transition-all motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 elev-1 cursor-pointer sm:px-2.5 ${
                inspectorOpen
                  ? "bg-primary text-primary-foreground border-primary elev-1"
                  : "border-border/70 bg-card/60 hover:bg-muted text-muted-foreground hover:text-foreground"
              }`}
            >
              <PanelRight className="size-3.5" />
              <span>Inspector</span>
              {inspectorBadge !== null && inspectorBadge > 0 && (
                <span className="rounded-full bg-primary/10 px-1 py-px font-mono text-xs tabular-nums text-primary">
                  {inspectorBadge}
                </span>
              )}
            </button>
          )}

          {/* New conversation */}
          <button
            type="button"
            onClick={() => onNewConversation(project?.id ?? null)}
            aria-label="Start new conversation"
            aria-keyshortcuts="Control+N"
            className="flex items-center gap-1 px-1.5 py-1.5 rounded-xl border border-border/70 bg-card/60 hover:bg-muted text-foreground text-xs font-medium motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 elev-1 cursor-pointer sm:px-2.5"
            title="Start new conversation (Ctrl+N)"
          >
            <Plus className="size-3.5" />
            <span className="hidden sm:inline">New</span>
          </button>
        </div>
      </div>

      {/* ΓöÇΓöÇ Breadcrumb: agent ΓåÆ project ΓåÆ conversation ΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇ */}
      <div className="mx-auto flex w-full min-w-0 max-w-4xl flex-nowrap items-center gap-1 overflow-hidden px-3 pb-2 text-xs text-muted-foreground sm:gap-1.5">
        {bot ? (
          <span className="flex items-center gap-1.5 min-w-0">
            <BotGlyph initials={botInitials(bot)} avatar={bot.avatar} presence={presence} />
            <span className="text-xs font-semibold truncate max-w-32">{botDisplayName(bot)}</span>
            <span className="hidden sm:inline-flex">
              <PresenceLine view={presence} />
            </span>
          </span>
        ) : (
          <span className="flex items-center gap-1.5 min-w-0">
            <LeadGlyph />
            <span className="text-xs font-semibold shrink-0">{DEFAULT_AGENT_NAME}</span>
            <span className="hidden min-w-0 truncate text-xs text-muted-foreground sm:inline">
              auto-routes, sees every conversation
            </span>
          </span>
        )}

        <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

        <span className="flex items-center gap-1 min-w-0">
          <FolderOpen className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
          {project ? (
            <span
              className="text-xs font-medium truncate max-w-40"
              title={`${project.name} ΓÇö status: ${projectStatusText(project.status)}`}
            >
              {project.name}
            </span>
          ) : projectKnown ? (
            <span className="text-xs text-muted-foreground italic">No project</span>
          ) : (
            <span className="text-xs text-destructive italic">project not in the loaded list</span>
          )}
        </span>

        <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

        <span className="flex items-center gap-1 min-w-0">
          <MessageSquare className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
          {title ? (
            <span className="min-w-0 truncate text-xs sm:max-w-56" title={title}>
              {title}
            </span>
          ) : (
            <span className="text-xs text-muted-foreground italic">New conversation</span>
          )}
        </span>
      </div>
    </div>
  );
}
