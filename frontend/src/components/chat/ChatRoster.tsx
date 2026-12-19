"use client";

import type React from "react";
import { useMemo, useState } from "react";
import { FileText, MessageSquare, Search } from "lucide-react";
import type { Thread } from "@/types/chat";
import type { SearchHit } from "@/lib/history-store";
import { text } from "@/lib/api-envelope";
import { threadTitle } from "@/lib/threads-ext";
import {
  filterRosterThreads as filterThreadsByMode,
  type RosterFilter,
} from "@/lib/chat-experience";

/**
 * The one roster surface for agents and chats.
 *
 * The sidebar used to be a stack of unrelated things: an agent/chat rail, a
 * second grouped thread list, a search box that replaced the rail entirely,
 * and a history footer. This component owns the roster half of that - search,
 * both result lists and the agent/chat body - while `ThreadSidebar` keeps only
 * the frame and the history footer.
 *
 * The workspace rail (`AppRail`, product areas) is deliberately NOT part of
 * the roster: it is its own navigation layer in `ChatView`. `ChatRoster`
 * renders no view destinations, and the test pins that.
 */
export interface ChatRosterProps {
  /** Every conversation the parent scoped to the current agent. */
  threads: Thread[];
  search: string;
  onSearchChange: (value: string) => void;
  activeThreadId: string | null;
  onSelectThread: (threadId: string) => void;
  /**
   * Server conversations matching the query, or `null` while no query has
   * been searched. These are raw Gateway rows, so the title is read through
   * `threadTitle` rather than touching `title` directly.
   */
  serverHits: Array<Record<string, unknown>> | null;
  /** Local message matches for the same query. */
  messageHits: SearchHit[];
  /** Why the last search failed, or null. Never rendered as "no results". */
  searchError: string | null;
  /** Why the conversation list could not be read, or null. */
  threadsError: string | null;
  /** Re-read the conversation list after a failure; omit to hide the retry. */
  onRetryThreads?: () => void;
  /** True while the conversation list is still being read. */
  threadsLoading?: boolean;
  /**
   * Thread ids the operator pinned, from the roster's shared pin store.
   *
   * Only the filter reads them here; the pin actions live on the rows in
   * `BotWorkspaceRail`, which owns the same persisted list.
   */
  pinnedThreadIds?: string[];
  /**
   * The agent/chat body, given the threads the search leaves visible. A
   * render prop rather than a node because the filtering is this component's
   * job: the body must show exactly the threads the roster decided on.
   */
  children: (visibleThreads: Thread[]) => React.ReactNode;
}

/**
 * The roster's filter: every thread whose title matches the query.
 *
 * An empty query returns the list untouched (not a copy that could drop
 * order), and matching is case-insensitive on the same title the rows show.
 * A thread with no title falls back to its id, so an untitled conversation is
 * still findable by id instead of disappearing from search.
 */
export function filterRosterThreads(
  threads: Thread[],
  search: string,
): Thread[] {
  const query = search.trim().toLowerCase();
  if (!query) return threads;
  return threads.filter((thread) =>
    ((thread.title || "").trim() || thread.thread_id)
      .toLowerCase()
      .includes(query),
  );
}

const FILTER_LABELS: Record<RosterFilter, string> = {
  all: "All",
  pinned: "Pinned",
  projects: "Projects",
};

export function ChatRoster({
  threads,
  search,
  onSearchChange,
  activeThreadId,
  onSelectThread,
  serverHits,
  messageHits,
  searchError,
  threadsError,
  onRetryThreads,
  threadsLoading = false,
  pinnedThreadIds = [],
  children,
}: ChatRosterProps): React.ReactElement {
  const [filter, setFilter] = useState<RosterFilter>("all");
  const searchedThreads = filterRosterThreads(threads, search);
  // The counts come from the same predicate the list uses, so a chip can never
  // promise rows the body then hides.
  const counts = useMemo(
    () => ({
      all: searchedThreads.length,
      pinned: filterThreadsByMode(searchedThreads, "pinned", pinnedThreadIds).length,
      projects: filterThreadsByMode(searchedThreads, "projects", pinnedThreadIds).length,
    }),
    [searchedThreads, pinnedThreadIds],
  );
  const visibleThreads = useMemo(
    () => filterThreadsByMode(searchedThreads, filter, pinnedThreadIds),
    [searchedThreads, filter, pinnedThreadIds],
  );
  const query = search.trim();
  // The server list (once it answers) is authoritative for the query; the
  // local list stands in while it is still being read.
  const searching = query.length >= 2 || serverHits !== null;

  return (
    <nav aria-label="Chat roster" data-roster="" className="flex flex-col">
      {/* Quick Search across conversations */}
      <div className="px-3 pt-2.5 pb-1 shrink-0">
        <div className="relative flex items-center">
          <Search
            aria-hidden="true"
            className="size-3.5 absolute left-2.5 text-muted-foreground"
          />
          <input
            type="text"
            value={search}
            onChange={(event) => onSearchChange(event.target.value)}
            placeholder="Search conversations…"
            aria-label="Search conversations"
            className="w-full bg-muted/50 border border-border/60 rounded-lg pl-8 pr-2.5 py-1.5 text-xs text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary/40 [@media(pointer:coarse)]:min-h-11"
          />
        </div>

        {/* One filter row for the conversation body. Counts are measured from
            the same list the body renders; a mode with nothing in it still
            shows its honest zero. */}
        <fieldset
          aria-label="Conversation filters"
          className="m-0 mt-1.5 flex min-w-0 items-center gap-1 border-0 p-0"
        >
          {(["all", "pinned", "projects"] as const).map((mode) => (
            <button
              key={mode}
              type="button"
              aria-pressed={filter === mode}
              onClick={() => setFilter(mode)}
              className={`inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] font-medium motion-safe:transition-colors motion-reduce:transition-none dur-fast focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-primary/50 [@media(pointer:coarse)]:min-h-11 ${
                filter === mode
                  ? "bg-primary/15 text-primary"
                  : "text-muted-foreground hover:bg-muted/60 hover:text-foreground"
              }`}
            >
              {FILTER_LABELS[mode]}
              <span className="tabular-nums opacity-70">{counts[mode]}</span>
            </button>
          ))}
        </fieldset>
        {searchError && (
          <p role="alert" className="text-xs text-destructive mt-1">
            {searchError}
          </p>
        )}
        {/* A failed conversation read keeps its reason. Without this the rail
            below would draw its empty groups and the failure would read as
            "you have no chats", which is a different and false claim. */}
        {threadsError && (
          <p
            role="alert"
            data-roster-error=""
            className="text-xs text-destructive mt-1"
          >
            Conversations could not be read. {threadsError}
            {onRetryThreads && (
              <button
                type="button"
                onClick={onRetryThreads}
                className="ml-1.5 rounded-md border border-current px-1.5 py-0.5 text-[11px] font-semibold hover:bg-destructive/10 motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11"
              >
                Retry
              </button>
            )}
          </p>
        )}
        {/* Loading is a skeleton, not the word "loading" over an empty list:
            the shape of a row says what is coming without claiming it arrived. */}
        {threadsLoading && threads.length === 0 && (
          <output
            className="mt-1.5 block space-y-1"
            aria-label="Loading conversations"
          >
            {[0, 1, 2].map((row) => (
              <div
                key={row}
                className="h-6 rounded-md bg-muted/60 motion-safe:animate-pulse motion-reduce:animate-none"
              />
            ))}
          </output>
        )}
      </div>

      {searching && (
        <div className="p-2 space-y-1">
          <p className="px-2 pt-1 text-[11px] font-semibold uppercase tracking-wide text-muted-foreground">
            Search results ({serverHits ? serverHits.length : visibleThreads.length})
          </p>
          {(serverHits ?? []).map((hit, index) => {
            const id = text(hit["thread_id"]) || text(hit["id"]) || String(index);
            const title =
              text(hit["title"]) || text(hit["display_name"]) || threadTitle(hit);
            return (
              <button
                key={id}
                type="button"
                data-roster-hit="server"
                aria-current={id === activeThreadId ? "page" : undefined}
                onClick={() => onSelectThread(id)}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left text-xs text-muted-foreground [@media(pointer:coarse)]:min-h-11 hover:bg-muted/60 hover:text-foreground motion-safe:transition-colors motion-reduce:transition-none"
              >
                <MessageSquare
                  aria-hidden="true"
                  className="size-3.5 text-primary shrink-0"
                />
                <span className="truncate flex-1">{title}</span>
              </button>
            );
          })}
          {serverHits === null &&
            visibleThreads.map((thread) => (
              <button
                key={thread.thread_id}
                type="button"
                data-roster-hit="local"
                aria-current={
                  thread.thread_id === activeThreadId ? "page" : undefined
                }
                onClick={() => onSelectThread(thread.thread_id)}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left text-xs text-muted-foreground [@media(pointer:coarse)]:min-h-11 hover:bg-muted/60 hover:text-foreground motion-safe:transition-colors motion-reduce:transition-none"
              >
                <MessageSquare
                  aria-hidden="true"
                  className="size-3.5 text-primary shrink-0"
                />
                <span className="truncate flex-1">
                  {thread.title || thread.thread_id}
                </span>
              </button>
            ))}
        </div>
      )}

      {messageHits.length > 0 && (
        <div className="p-2 pt-0 space-y-1">
          <p className="px-2 pt-2 text-[11px] font-semibold uppercase tracking-wide text-muted-foreground">
            In messages ({messageHits.length})
          </p>
          {messageHits.map((hit) => (
            <button
              key={`${hit.thread_id}-${hit.messageId}`}
              type="button"
              data-roster-hit="message"
              aria-current={
                hit.thread_id === activeThreadId ? "page" : undefined
              }
              onClick={() => onSelectThread(hit.thread_id)}
              className="w-full flex items-start gap-2.5 px-3 py-2 rounded-lg text-left motion-safe:transition-all motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 text-muted-foreground hover:bg-muted/50 hover:text-foreground"
            >
              <FileText
                aria-hidden="true"
                className="size-3.5 shrink-0 opacity-60 mt-0.5"
              />
              <span className="flex-1 min-w-0">
                <span className="block truncate text-xs font-medium">
                  {hit.title}
                </span>
                <span className="block truncate text-xs opacity-80">
                  {hit.snippet}
                </span>
              </span>
            </button>
          ))}
        </div>
      )}

      {filter !== "all" && searchedThreads.length > 0 && visibleThreads.length === 0 && (
        <p className="px-3 pb-1 text-[11px] text-muted-foreground">
          {filter === "pinned"
            ? "Nothing pinned yet. Pin a chat from its row in the sidebar."
            : "Nothing is in a project yet."}
        </p>
      )}

      {children(visibleThreads)}
    </nav>
  );
}
