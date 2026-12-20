"use client";

import type React from "react";
import { ChevronRight, Share2 } from "lucide-react";
import {
  conversationAgentLabel,
  conversationMessageCountLabel,
  type Project,
  type ProjectThread,
} from "@/lib/projects";
import { moveThread } from "@/lib/threads-ext";
import { absoluteStamp, relTime } from "@/lib/time";
import { Badge } from "@/components/ui";
import type { ProjectConversationListRow } from "@/components/projects/project-types";
import type { Thread } from "@/types/chat";

export interface ProjectConversationRowsProps {
  project: Project;
  conversationRows: ProjectConversationListRow[];
  onOpenThread: (id: string) => void;
  shareExistingThread: (
    project: Project,
    thread: Pick<Thread, "thread_id" | "title">,
  ) => Promise<void>;
  act: (fn: () => Promise<void>, ok: string) => Promise<boolean>;
  setThreads: React.Dispatch<React.SetStateAction<Record<string, ProjectThread[]>>>;
  onThreadsChanged: (() => void) | undefined;
}

export function ProjectConversationRows(props: ProjectConversationRowsProps) {
  const { project: p, conversationRows, shareExistingThread, act, setThreads } = props;
  return (
                                  <ul className="space-y-1">
                                    {conversationRows.map((row) => (
                                      <li
                                        key={row.threadId}
                                        className="flex flex-wrap items-center gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2.5 py-1.5"
                                      >
                                        <button
                                          type="button"
                                          onClick={() => props.onOpenThread(row.threadId)}
                                          className="min-w-0 flex-1 truncate text-left text-xs font-medium text-agent-ink-primary hover:underline"
                                          title={row.threadId}
                                        >
                                          {row.title}
                                        </button>
                                        <Badge
                                          tone={row.botName ? "purple" : "gray"}
                                          title={row.botName ? `Bound bot: ${row.botName}` : "No specialist bot is bound; the default agent handles it"}
                                        >
                                          {conversationAgentLabel(row.botName)}
                                        </Badge>
                                        {!row.recorded && (
                                          <Badge
                                            tone="amber"
                                            title="The workspace chat list has it, but the project's own record has not loaded it"
                                          >
                                            workspace only
                                          </Badge>
                                        )}
                                        <span
                                          className="shrink-0 text-xs tabular-nums text-agent-ink-tertiary"
                                          title="Messages stored on this conversation"
                                        >
                                          {conversationMessageCountLabel(row.messageCount)}
                                        </span>
                                        <span
                                          className="shrink-0 text-xs text-agent-ink-tertiary"
                                          title={absoluteStamp(row.updatedAt) ?? "no last-activity time reported"}
                                        >
                                          {relTime(row.updatedAt) ?? "no date"}
                                        </span>
                                        <button
                                          type="button"
                                          onClick={() => props.onOpenThread(row.threadId)}
                                          className="inline-flex shrink-0 items-center gap-0.5 text-xs font-semibold text-agent-ink-primary hover:underline"
                                        >
                                          Open <ChevronRight aria-hidden="true" className="size-3" />
                                        </button>
                                        <button
                                          type="button"
                                          onClick={() =>
                                            void shareExistingThread(p, { thread_id: row.threadId, title: row.title })
                                          }
                                          className="inline-flex items-center gap-0.5 text-xs text-agent-ink-tertiary hover:text-agent-ink-primary"
                                          title="Announce this conversation in the project room (no @mention, so no bot turn is queued)"
                                        >
                                          <Share2 className="size-3" /> Share
                                        </button>
                                        <button
                                          type="button"
                                          onClick={() => {
                                            void act(() => moveThread(row.threadId, null), "Moved out of project.").then((confirmed) => {
                                              if (!confirmed) return;
                                              setThreads((previous) => ({
                                                ...previous,
                                                [p.id]: (previous[p.id] || []).filter((thread) => thread.thread_id !== row.threadId),
                                              }));
                                              // The parent view groups by project and owns the
                                              // header picker, so it must re-read real state.
                                              props.onThreadsChanged?.();
                                            });
                                          }}
                                          className="text-xs text-agent-ink-tertiary hover:text-agent-status-error"
                                          title="Remove from project"
                                        >
                                          Remove
                                        </button>
                                      </li>
                                    ))}
                                  </ul>
  );
}
