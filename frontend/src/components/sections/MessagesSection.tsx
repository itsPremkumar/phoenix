"use client";

// The Messages shell: it declares the public props and composes the workspace.
//
// State, reads and handlers live in `messages/useMessagesWorkspace`; every panel
// (conversation list, room header/transcript/composer, details rail) lives under
// `components/messages/`. The composition below is the original section's own,
// with the panels mounted where they were.

import { Pause, Play, RefreshCw } from "lucide-react";
import { Btn, EmptyState, ErrorBox } from "@/components/ui";
import { MasterDetail, PageHeader } from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Sheet } from "@/components/primitives/overlays/Sheet";
import { ConversationList } from "@/components/messages/ConversationList";
import { MessagesFilterBar } from "@/components/messages/MessagesFilterBar";
import { RoomSwitcher } from "@/components/messages/RoomSwitcher";
import { RoomView } from "@/components/messages/RoomView";
import { SearchResults } from "@/components/messages/SearchResults";
import { ShortcutHelp } from "@/components/messages/ShortcutHelp";
import { useMessagesWorkspace } from "@/components/messages/useMessagesWorkspace";

export function MessagesSection(props: {
  threadId: string | null;
  botNames: string[];
  /**
   * One-shot request from another surface (a project card's Room shortcut, the
   * project hub's room panel) to open ONE room here.
   *
   * A project's room is named by the crew service, so the caller passes the
   * name the server gave rather than composing one — and the transcript it
   * opens is this view's own, with the roster, activity and composer that go
   * with a room.
   */
  openRoomRequest?: { name: string; nonce: number } | null;
  /** Acknowledge the request above, so it cannot re-fire on the next mount. */
  onOpenRoomRequestHandled?: () => void;
  /**
   * Open a project's full read from the opened room.
   *
   * A project's room names the project it is bound to; this is how that name
   * reaches the project's own hub, so the hub's *Room* shortcut is a step in a
   * task rather than a dead end.
   */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
}) {
  const model = useMessagesWorkspace(props);
  const {
    deletingMsg,
    error,
    listIsSheet,
    listSheetOpen,
    live,
    load,
    mergingRoom,
    onDeleteMessage,
    onMergeSubgroups,
    searchActive,
    sel,
    setDeletingMsg,
    setListSheetOpen,
    setLive,
    setMergingRoom,
    totalUnread,
  } = model;

  const listSheet = listIsSheet && listSheetOpen;

  return (
    <div className="flex-1 flex flex-col min-h-0 overflow-hidden">
      <div className="grid w-full min-h-0 flex-1 grid-rows-[auto_minmax(0,1fr)] gap-3 px-3 py-3 sm:px-5">
        <PageHeader
          title="Messages"
          description="Group rooms and direct threads in one inbox, with the open room's transcript, roster, activity and composer. External conversations live in the External Phoenix view."
          badge={
            totalUnread > 0 ? (
              <span
                className="rounded-full bg-primary px-1.5 py-0.5 text-xs font-bold text-primary-foreground"
                aria-label={`${totalUnread} unread messages`}
              >
                {totalUnread}
              </span>
            ) : undefined
          }
          actions={
            <>
              <ShortcutHelp model={model} />
              <Btn
                variant="ghost"
                onClick={() => setLive((v) => !v)}
                title="Auto-refresh every 10 seconds"
              >
                {live ? (
                  <Pause className="size-3.5" aria-hidden="true" />
                ) : (
                  <Play className="size-3.5" aria-hidden="true" />
                )}{" "}
                {live ? "Live" : "Poll"}
              </Btn>
              <button
                type="button"
                onClick={() => load()}
                className="p-2 rounded-lg text-agent-ink-secondary motion-safe:transition-colors motion-reduce:transition-none dur-fast hover:bg-agent-surface-raised hover:text-agent-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/60 [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
                title="Refresh"
                aria-label="Refresh conversations"
              >
                <RefreshCw className="size-4" aria-hidden="true" />
              </button>
            </>
          }
          tabs={<MessagesFilterBar model={model} />}
        />
        <MasterDetail
          breakpoint="md"
          listLabel="Conversations"
          listWidth={320}
          list={<ConversationList model={model} />}
          detail={
            searchActive ? (
              <SearchResults model={model} />
            ) : sel ? (
              <RoomView model={model} />
            ) : null
          }
          empty={
            <div className="flex h-full items-center justify-center p-6">
              <EmptyState
                title="Pick a conversation"
                hint="Choose a group or a direct thread on the left — like WhatsApp, everything lands here."
              />
            </div>
          }
        />
        {/* Legacy list-sheet layout: the inbox slides in from the left. The
            Sheet traps focus and returns it to the header control that
            opened it; its close button is the way out besides the backdrop
            and Escape. (At >=768px the list is a permanent column now.) */}
        <Sheet
          open={listSheet}
          onClose={() => setListSheetOpen(false)}
          side="left"
          title="Conversations"
        >
          {/* `inSheet` marks this as the visible copy: the master column's
              copy yields while the sheet is open, so the inbox is mounted
              visibly exactly once. */}
          <ConversationList model={model} inSheet />
        </Sheet>
      </div>
      {/* A failed read is announced, not only painted: the reason arrives
          asynchronously and a screen reader must hear it. */}
      {error && (
        <div className="shrink-0 p-2" role="alert" aria-live="assertive">
          <ErrorBox message={error} onRetry={() => load()} />
        </div>
      )}
      <RoomSwitcher model={model} />
      <ConfirmDialog
        open={mergingRoom !== null}
        onCancel={() => setMergingRoom(null)}
        onConfirm={async () => {
          if (mergingRoom === null) return;
          await onMergeSubgroups(mergingRoom);
          setMergingRoom(null);
        }}
        title={`Merge every subgroup of "${mergingRoom ?? ""}"?`}
        description="Messages and members move into this group; the subgroups are removed."
        confirmLabel="Merge subgroups"
        destructive
      />
      <ConfirmDialog
        open={deletingMsg !== null}
        onCancel={() => setDeletingMsg(null)}
        onConfirm={async () => {
          if (!deletingMsg) return;
          await onDeleteMessage(deletingMsg);
          setDeletingMsg(null);
        }}
        title="Delete this message?"
        description="Replies to it keep pointing here."
        confirmLabel="Delete message"
        destructive
      />
    </div>
  );
}
