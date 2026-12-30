"use client";

import { ChevronDown, ChevronRight, Code2, FolderOpen, MessageSquare } from "lucide-react";
import { BotGlyph, LeadGlyph, PresenceLine } from "@/components/chat-shell/Honest";
import { botPresence, conversationTitle, projectStatusText } from "@/lib/chat-shell";
import { DEFAULT_AGENT_AVATAR, DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import type { Project } from "@/lib/projects";
import { type BotProfile, botDisplayName, botInitials } from "@/types/bots";
import type { Thread } from "@/types/chat";

type ChatBreadcrumbVariant = "chat" | "project-context";

export interface ChatBreadcrumbProps {
  bot: BotProfile | null;
  project: Project | null;
  /** True when a project is selected but its name could not be resolved. */
  projectKnown: boolean;
  thread: Thread | null;
  variant: ChatBreadcrumbVariant;
}

/** Resolve the presence line shown for a bot, with the default-agent fallback. */
export function resolveHeaderPresence(bot: BotProfile | null) {
  return bot
    ? botPresence(bot)
    : { state: "unrecorded" as const, label: `${DEFAULT_AGENT_NAME} auto-routes`, raw: null };
}

/**
 * The agent avatar tile content: emoji avatar, bot icon, or the default agent
 * face. The container and default-image styling differ between headers, so they
 * are passed in to keep each header's exact appearance.
 */
export function BotIdentityAvatar(props: {
  bot: BotProfile | null;
  containerClassName: string;
  imageClassName: string;
}) {
  const { bot, containerClassName, imageClassName } = props;
  return (
    <div className={containerClassName}>
      {bot?.avatar ? (
        <span className="text-base">{bot.avatar}</span>
      ) : bot ? (
        <Code2 className="size-5 text-primary" />
      ) : (
        /* The default agent's own face, sized to sit inside the 40px tile the
           way an emoji avatar does. Decorative - the name and role sit beside
           it. */
        <img src={DEFAULT_AGENT_AVATAR} alt="" className={imageClassName} />
      )}
    </div>
  );
}

/** Bot display name + chevron used in the header identity trigger. */
export function BotIdentityName(props: { bot: BotProfile | null; chevronClassName: string }) {
  const { bot, chevronClassName } = props;
  return (
    <>
      <span className="font-semibold text-sm text-foreground truncate">
        {bot ? botDisplayName(bot) : DEFAULT_AGENT_NAME}
      </span>
      <ChevronDown className={chevronClassName} />
    </>
  );
}

/**
 * The breadcrumb row: agent -> project -> conversation.
 *
 * Shared by `ChatHeader` and `ProjectContextHeader` so the identity/project/thread
 * breadcrumb logic stays in one place. The `variant` preserves the
 * layout/typography differences each header owns (the chat header is denser and
 * responsive; the project-context header uses the original compact styling).
 */
export function ChatBreadcrumb(props: ChatBreadcrumbProps) {
  const { bot, project, projectKnown, thread, variant } = props;

  const presence = resolveHeaderPresence(bot);
  const title = conversationTitle(thread);

  const isChat = variant === "chat";
  const textSize = isChat ? "text-xs" : "text-[11px]";

  return (
    <div
      className={
        isChat
          ? "mx-auto flex w-full min-w-0 max-w-4xl flex-nowrap items-center gap-1 overflow-hidden px-3 pb-2 text-xs text-muted-foreground sm:gap-1.5"
          : "px-4 pb-1 text-[11px] text-muted-foreground flex items-center gap-1.5 overflow-hidden"
      }
    >
      {bot ? (
        <span className="flex items-center gap-1.5 min-w-0">
          <BotGlyph initials={botInitials(bot)} avatar={bot.avatar} presence={presence} />
          <span className={`${textSize} font-semibold truncate max-w-32`}>
            {botDisplayName(bot)}
          </span>
          {isChat ? (
            <span className="hidden sm:inline-flex">
              <PresenceLine view={presence} />
            </span>
          ) : (
            <PresenceLine view={presence} />
          )}
        </span>
      ) : (
        <span className="flex items-center gap-1.5 min-w-0">
          <LeadGlyph />
          <span className={`${textSize} font-semibold shrink-0`}>{DEFAULT_AGENT_NAME}</span>
          <span
            className={
              isChat
                ? "hidden min-w-0 truncate text-xs text-muted-foreground sm:inline"
                : "text-[11px] text-muted-foreground truncate min-w-0"
            }
          >
            auto-routes, sees every conversation
          </span>
        </span>
      )}

      <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

      <span className="flex items-center gap-1 min-w-0">
        <FolderOpen className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
        {project ? (
          <span
            className={`${textSize} font-medium truncate max-w-40`}
            title={`${project.name} — status: ${projectStatusText(project.status)}`}
          >
            {project.name}
          </span>
        ) : projectKnown ? (
          <span className={`${textSize} text-muted-foreground italic`}>No project</span>
        ) : (
          <span className={`${textSize} text-destructive italic`}>
            project not in the loaded list
          </span>
        )}
      </span>

      <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

      <span className="flex items-center gap-1 min-w-0">
        <MessageSquare className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
        {title ? (
          <span
            className={
              isChat ? "min-w-0 truncate text-xs sm:max-w-56" : "text-[11px] truncate max-w-56"
            }
            title={title}
          >
            {title}
          </span>
        ) : (
          <span className={`${textSize} text-muted-foreground italic`}>New conversation</span>
        )}
      </span>
    </div>
  );
}
