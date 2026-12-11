"use client";

// Search as a mode: the panel that replaces the conversation body while the
// search box holds a query.
//
// The inbox list stays mounted beside it - only the open conversation's body
// is swapped. Every hit opens through the workspace's own handlers and then
// leaves the mode, because the opened room is what the results were covering.

import { Search } from "lucide-react";
import { Btn, EmptyState, ErrorBox, SkeletonList, inputCls } from "@/components/ui";
import { searchState } from "./search";
import type { MessageHit, RoomHit } from "./search";
import type { MessagesModel } from "./useMessagesWorkspace";

/** One hit row's shared chrome: full-width button, hairline divider. */
const HIT_ROW =
  "w-full text-left px-3 py-2.5 border-b border-border/40 motion-safe:transition-colors motion-reduce:transition-none dur-fast hover:bg-muted/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60 [@media(pointer:coarse)]:min-h-11";

/** A group heading: the group's name and its measured count. */
const GROUP_HEADING =
  "sticky top-0 z-10 flex items-baseline gap-2 px-3 py-1.5 bg-card/95 backdrop-blur border-b border-border/60 text-xs font-bold uppercase tracking-wider text-muted-foreground";

export function SearchResults({ model }: { model: MessagesModel }) {
  const {
    dms,
    exitSearch,
    fmtTime,
    load,
    loading,
    linkUnavailable,
    onSearchKeyDown,
    openDm,
    openLink,
    openRoom,
    requestJump,
    search,
    searchActive,
    searchError,
    searchHits,
    searchUnreadRooms,
    setSearch,
  } = model;

  // The shell mounts this panel only while a query is active; the guard keeps
  // the no-match sentence from ever claiming a match for "".
  if (!searchActive) return null;

  const state = searchState({
    loading,
    error: searchError,
    messageCount: searchHits.messages.length,
    roomCount: searchHits.rooms.length,
  });

  /**
   * Open one message hit and leave search.
   *
   * The hit's id rides along as a jump request, so the conversation opens on
   * the matched message - `RoomTranscript` scrolls it into view and highlights
   * it - instead of wherever the transcript happened to be scrolled. Each
   * target kind opens through its own handler.
   */
  const openMessage = (hit: MessageHit) => {
    const target = hit.target;
    requestJump(target, hit.id);
    if (target.kind === "group") {
      void openRoom(target.name);
    } else if (target.kind === "dm") {
      const thread = dms.find((d) => d.peer === target.peer);
      openDm(target.peer, thread?.messages ?? []);
    } else {
      openLink(target.remote);
    }
    exitSearch();
  };

  const openRoomHit = (hit: RoomHit) => {
    void openRoom(hit.name);
    exitSearch();
  };

  return (
    <div
      className="flex h-full min-h-0 flex-col bg-background"
      data-messages-search-results
      aria-label="Search results"
    >
      <header className="shrink-0 flex items-center gap-3 px-4 py-2.5 border-b border-border/60 bg-card/60 backdrop-blur">
        <Search className="size-4 text-muted-foreground" aria-hidden="true" />
        <div className="flex-1 min-w-0">
          <p className="text-sm font-semibold truncate leading-tight">Search</p>
          <p className="text-xs text-muted-foreground truncate">
            Results for “{search.trim()}”
          </p>
        </div>
        <Btn variant="ghost" onClick={exitSearch}>
          Clear search
        </Btn>
      </header>

      {/* Below lg the master list is hidden as soon as a detail exists, which
          would take the one search field away mid-query. Same state, same
          handler, only where the list cannot be. */}
      <div className="lg:hidden shrink-0 p-3 border-b border-border/60">
        <input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={onSearchKeyDown}
          placeholder="Search chats…"
          aria-label="Search chats"
          className={inputCls}
        />
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto">
        {state === "loading" ? (
          <div className="p-3">
            <SkeletonList rows={6} />
          </div>
        ) : state === "error" ? (
          <div className="p-3" role="alert">
            <ErrorBox
              message={`Search could not read every source. ${searchError ?? "No reason was given."}`}
              onRetry={() => load()}
            />
          </div>
        ) : (
          <>
            {/* Hits came back, but a source still failed: disclose it above
                them rather than hiding what was read or claiming a clean
                result. */}
            {searchError && (
              <div className="p-3" role="alert">
                <ErrorBox
                  message={`Some sources could not be searched. ${searchError}`}
                  onRetry={() => load()}
                />
              </div>
            )}
            {/* A disabled Link is a feature state, not a failed read: one
                quiet line, no ErrorBox, so the no-match state stays reachable
                on a default install. */}
            {linkUnavailable && (
              <p
                className="px-3 py-2 text-xs text-muted-foreground"
                data-search-link-unavailable
              >
                Phoenix Link is not configured, so its messages were not
                searched.
              </p>
            )}
            {/* Rooms whose history was never opened cannot be message-searched.
                Saying how many keeps the empty section below from reading as a
                clean "nothing there" when part of the workspace was never read. */}
            {searchUnreadRooms.length > 0 && (
              <p className="px-3 py-2 text-xs text-agent-status-attention">
                {searchUnreadRooms.length} room
                {searchUnreadRooms.length === 1 ? "" : "s"} excluded from
                message search — history has not been read yet. Room names are
                still searched. Not a clean result.
              </p>
            )}
            {state === "empty" ? (
              <div className="p-3">
                <EmptyState
                  title={`No room or message matches "${search.trim()}"`}
                  hint="Try a shorter word, a sender name, or a room member."
                />
              </div>
            ) : (
              <>
                {searchHits.messages.length > 0 && (
                  <section aria-label="Message results">
                    <h3 className={GROUP_HEADING}>
                      Messages
                      <span className="font-normal tabular-nums">
                        {searchHits.messages.length}
                      </span>
                    </h3>
                    {searchHits.messages.map((hit) => (
                      <button
                        key={`${hit.target.kind}:${hit.id}`}
                        type="button"
                        onClick={() => openMessage(hit)}
                        className={HIT_ROW}
                        data-search-hit="message"
                      >
                        <span className="flex items-center gap-2">
                          <span className="text-xs font-semibold truncate">
                            {hit.place}
                          </span>
                          <span className="ml-auto shrink-0 text-xs text-muted-foreground tabular-nums">
                            {fmtTime(hit.at)}
                          </span>
                        </span>
                        <span className="block mt-0.5 text-xs text-muted-foreground truncate">
                          {hit.sender}
                        </span>
                        <span className="block mt-0.5 text-xs line-clamp-2">
                          {hit.snippet}
                        </span>
                      </button>
                    ))}
                  </section>
                )}
                {searchHits.rooms.length > 0 && (
                  <section aria-label="Room results">
                    <h3 className={GROUP_HEADING}>
                      Rooms
                      <span className="font-normal tabular-nums">
                        {searchHits.rooms.length}
                      </span>
                    </h3>
                    {searchHits.rooms.map((hit) => (
                      <button
                        key={hit.id}
                        type="button"
                        onClick={() => openRoomHit(hit)}
                        className={HIT_ROW}
                        data-search-hit="room"
                      >
                        <span className="flex items-center gap-2">
                          <span className="text-xs font-semibold truncate">
                            # {hit.name}
                          </span>
                          <span className="ml-auto shrink-0 text-xs text-muted-foreground tabular-nums">
                            {hit.members.length} member
                            {hit.members.length === 1 ? "" : "s"}
                          </span>
                        </span>
                        <span className="block mt-0.5 text-xs text-muted-foreground truncate">
                          {hit.members.length > 0
                            ? `${hit.members.slice(0, 6).join(", ")}${
                                hit.members.length > 6
                                  ? ` +${hit.members.length - 6} more`
                                  : ""
                              }`
                            : "No members reported"}
                        </span>
                      </button>
                    ))}
                  </section>
                )}
              </>
            )}
          </>
        )}
      </div>
    </div>
  );
}
