"use client";

// The Messages workspace's composition surface.
//
// `MessagesSection.tsx` is the shell: it declares the public props and composes
// the panels. This hook composes the workspace's own hooks - the inbox and
// open-room model, presence, activity, polls and the room stream - and keeps
// the shell state they share: the selection, the rail and layout, the new-group
// dialog, the jump request and the one keyboard map. Each extracted hook holds
// the section's original code moved verbatim, so behavior is unchanged.

import { useEffect, useRef, useState } from "react";
import {
  listRoomTemplates,
  createSubgroup,
  mergeGroups,
  type RoomTemplateInfo,
} from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { targetIsOpen, type SearchTarget } from "./search";
import type { InboxScope } from "./inbox";
import {
  fieldOwnsEscape,
  isEditableFocus,
  resolveShortcut,
  stepConversation,
  type ShortcutAction,
  type ShortcutContext,
} from "./keymap";
import { layoutFlags, messagesLayout, type MessagesLayout } from "./layout";
import type { ContextTabId } from "./context-rail";
import { hasOpenOverlay } from "@/lib/a11y";
import type { Filter, GroupsTab, Selection } from "./types";
import { useRoomSse } from "./use-room-sse";
import { useRoomActivity } from "./use-room-activity";
import { useRoomPolls } from "./use-room-polls";
import { useRoomPresence } from "./use-room-presence";
import { useRoomList } from "./use-room-list";

/**
 * The public props the shell declares.
 *
 * They are mirrored here because the hook is the module boundary that reads
 * them; the shell keeps the same inline shape as its exported signature.
 */
export interface MessagesWorkspaceInput {
  threadId: string | null;
  botNames: string[];
  openRoomRequest?: { name: string; nonce: number } | null;
  onOpenRoomRequestHandled?: () => void;
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
}


export function useMessagesWorkspace(props: MessagesWorkspaceInput) {
  const [filter, setFilter] = useState<Filter>("all");
  const [scope, setScope] = useState<InboxScope>("all");
  const [search, setSearch] = useState("");


  const [error, setError] = useState<string | null>(null);
  const [sel, setSel] = useState<Selection | null>(null);
  const presence = useRoomPresence({ setError });
  const { loadPresence } = presence;
  /**
   * The open room's read state, and the reason a read failed.
   *
   * `roomMsgs[name]` is only written on a SUCCESSFUL read, so a failed
   * `getRoom` left the key absent and `activeMsgs` fell back to `[]` — the
   * transcript then rendered `EmptyState` "No messages yet — Say hello below".
   * A 404, a 500 and a genuinely quiet room were the same screen, and the
   * error box sat at the very bottom of the page, below the composer. This is
   * the same three-state model `TeamOpsSection.openMessages` already uses.
   */


  /** Transcript search inside the open room. */
  const [roomSearch, setRoomSearch] = useState("");
  /**
   * The message a search hit asked the open conversation to reveal.
   *
   * The transcript clears it once it either scrolls the row into view or
   * reports that the row is not in the loaded history - a jump is a one-shot
   * request, not a selection.
   */
  const [jumpTarget, setJumpTarget] = useState<{
    target: SearchTarget;
    messageId: string;
  } | null>(null);
  const pollApi = useRoomPolls({ sel });
  const { loadPolls, setPolls } = pollApi.exposed;
  const { pollsRoom, setPollsError, setPollsLoading } = pollApi.internal;
  /** The template the new-group dialog will provision from. */
  const [createTemplate, setCreateTemplate] = useState("none");
  const [templates, setTemplates] = useState<RoomTemplateInfo[]>([]);


  /**
   * Whether the context rail is open, remembered per room for this mount.
   *
   * The rail is a third column only at 1280+ and a sheet below it, so a room's
   * first visit defaults to open on a wide viewport and closed on a narrow
   * one. Once the operator toggles it, that choice sticks for THAT room while
   * this state lives; there is deliberately no persistence beyond it.
   */
  const [railOpenByRoom, setRailOpenByRoom] = useState<Record<string, boolean>>({});
  /**
   * The rail's selected tab.
   *
   * Lifted out of the rail so an entry point can name the tab it wants while
   * the rail is already open: "Details" must switch to Details, and the member
   * count must switch to Members, instead of landing on whatever tab was last
   * shown.
   */
  const [railTab, setRailTab] = useState<ContextTabId>("members");
  /**
   * The viewport's shape, from the one responsive helper.
   *
   * `layout.ts` owns the four widths; this only tracks the width it reads.
   * `railWide` stays the rail's own branch flag and is true only in the
   * three-column layout, so 1024-1279 gets the rail as a right sheet while the
   * 1024 query keeps deciding the inbox/conversation split it always did.
   */
  const [layout, setLayout] = useState<MessagesLayout>("three-column");
  /** The inbox as a left sheet (768-1023), opened from the header's back control. */
  const [listSheetOpen, setListSheetOpen] = useState(false);
  useEffect(() => {
    // Runs after hydration, so server and client markup stay identical.
    const apply = () => {
      const next = messagesLayout(window.innerWidth);
      setLayout(next);
      // A sheet has no meaning once the inbox is a column again.
      if (!layoutFlags(next).listIsSheet) setListSheetOpen(false);
    };
    if (typeof window.matchMedia !== "function") {
      apply();
      return;
    }
    const queries = [
      window.matchMedia("(min-width: 768px)"),
      window.matchMedia("(min-width: 1024px)"),
      window.matchMedia("(min-width: 1280px)"),
    ];
    apply();
    for (const query of queries) query.addEventListener("change", apply);
    return () => {
      for (const query of queries) query.removeEventListener("change", apply);
    };
  }, []);
  const { listIsSheet } = layoutFlags(layout);
  const railWide = layout === "three-column";
  /** The Ctrl/Cmd+K room switcher. */
  const [switcherOpen, setSwitcherOpen] = useState(false);
  /** The `?` keyboard map. */
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  /** The room a rail toggle addresses; every conversation gets its own entry. */
  const railRoomKey = sel
    ? sel.kind === "group"
      ? `group:${sel.name}`
      : `dm:${sel.peer}`
    : null;
  const showDetails = railRoomKey
    ? (railOpenByRoom[railRoomKey] ?? railWide)
    : false;
  const setShowDetails = (
    next: boolean | ((open: boolean) => boolean),
    tab?: ContextTabId,
  ) => {
    if (!railRoomKey) return;
    // A named tab is the point of the request: it applies whether the rail was
    // closed or already open, so opening Details from the Members tab switches
    // instead of doing nothing.
    if (tab) setRailTab(tab);
    setRailOpenByRoom((prev) => {
      const current = prev[railRoomKey] ?? railWide;
      const open = typeof next === "function" ? next(current) : next;
      return { ...prev, [railRoomKey]: open };
    });
  };
  const [showNewGroup, setShowNewGroup] = useState(false);
  const [newGroup, setNewGroup] = useState({ name: "", members: "" });
  /** Company scope for the new group. Empty means an unscoped group. */
  const [newGroupCompany, setNewGroupCompany] = useState("");
  /** Existing group this new one should be nested under, if any. */
  const [newGroupParent, setNewGroupParent] = useState("");
  /** Project scope for the new group. Empty means unscoped. */
  const [newGroupProject, setNewGroupProject] = useState("");

  const [creatingRoom, setCreatingRoom] = useState(false);
  const [live, setLive] = useState(false);

  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  /** Parent for the open "add a group inside this one" form. */
  const [subgroupFor, setSubgroupFor] = useState<string | null>(null);
  /**
   * Which view of the GROUPS section is on screen — the list by default.
   *
   * The flat list answers "who is here and what are they doing" for every
   * group at a glance; the nested tree and the live working lens are one
   * click away. Exactly one lens renders at a time, so the section never
   * lists a room twice.
   */
  const [groupsTab, setGroupsTab] = useState<GroupsTab>("all");


  /** The composer's message field, focused by the `/` chord. */
  const composerRef = useRef<HTMLInputElement>(null);


  const activity = useRoomActivity({ sel, live });


  const list = useRoomList({
    props,
    sel,
    setSel,
    error,
    setError,
    filter,
    scope,
    search,
    roomSearch,
    setFilter,
    setSearch,
    live,
    setListSheetOpen,
    presence,
    activity,
  });
  const {
    activeConvId,
    allConvs,
    draft,
    exitSearch,
    load,
    mentionRows,
    openConversation,
    openRoom,
    rooms,
    scopedConvs,
    searchActive,
    setDraft,
  } = list;

  // The room subscription and its typing state live in their own hook. It
  // is called here, where the effect was, so the effect order is unchanged.
  const sse = useRoomSse({
    sel,
    openRoom,
    loadPolls,
    pollsRoom,
    setPolls,
    setPollsError,
    setPollsLoading,
  });

  // Templates for the new-group dialog: fetched once, quietly.
  useEffect(() => {
    void listRoomTemplates()
      .then((rows) => setTemplates(rows))
      .catch(() => setTemplates([]));
  }, []);


  // Read receipts: while the room is open and its transcript is loaded, the
  // newest message is marked read by the operator - but only when the operator
  // can actually see it (the tab is visible and the transcript is at the
  // bottom). An SSE arrival in a hidden tab or while reading history still
  // lands in the transcript; it just does not claim to have been seen.


  /**
   * Presence for EVERY group row, not just the open one.
   *
   * The list tab claims "which bots are here, and is any of them working" for
   * every room, so every room's roster is read — `load()` produces a fresh
   * `rooms` array on each poll, which is what makes the dots follow real time.
   * Rooms settle independently through `loadPresence`'s per-room writes, so a
   * slow or failed room never blocks or blanks the rest of the list.
   */
  // External sync: reads each room's presence from the Gateway and opens the
  // first room when none is selected; both are server-driven, not derivable.
  useEffect(() => {
    for (const r of rooms) void loadPresence(r.name);
    const firstRoom = rooms[0];
    if (!sel && firstRoom) {
      void openRoom(firstRoom.name);
    }
  }, [rooms, sel, loadPresence, openRoom]);

  const onCreateSubgroup = async (
    parentName: string,
    body: { name: string; topic: string; summary: string; inherit: boolean },
  ) => {
    // The form's handlers are void-typed, so a refusal is reported here (the
    // same error line the merge path below uses) instead of rejecting out of
    // them; the form stays open with its fields intact.
    try {
      await createSubgroup(parentName, body);
      setSubgroupFor(null);
      await load(true);
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const onMergeSubgroups = async (roomName: string) => {
    // The server reports which children merged and which did not; a partial
    // merge must not be painted as a clean one. Confirmation is the
    // ConfirmDialog at the end of this component, so reaching here means the
    // operator already accepted it.
    setSubgroupFor(null);
    try {
      const result = await mergeGroups(roomName);
      const merged = Number(result["merged_count"] ?? 0);
      const total = Number(result["children_total"] ?? 0);
      const failed = Array.isArray(result["failed"]) ? result["failed"].length : 0;
      if (merged === 0 && total === 0) {
        setError(`"${roomName}" has no subgroups to merge.`);
      } else if (merged < total || failed > 0) {
        setError(
          `Merged ${merged} of ${total} subgroups into "${roomName}"${failed ? `, ${failed} failed` : ""}.`,
        );
      }
      await load(true);
      if (sel?.kind === "group" && sel.name === roomName)
        await openRoom(roomName);
    } catch (e) {
      setError(errMsg(e));
    }
  };


  /**
   * Keep the transcript at the newest message — but only when that is what the
   * operator wants.
   *
   * This used to depend on the `roomMsgs` and `dms` OBJECT identities. With
   * Live polling on, `load(true)` reassigns `dms` to a fresh array every ten
   * seconds whether or not anything arrived, so the scroller was dragged back
   * to the bottom mid-sentence: scroll up to check a link, wait ten seconds,
   * and you were at the end again with nothing on screen saying it had moved.
   *
   * Two guards, both about not taking a decision away from the operator:
   *
   * - `atBottomRef` is false while they are parked away from the end, so a new
   *   message never yanks them out of the history they were reading. It is
   *   restored by their own scroll back down, not by a timeout.
   * - The trigger is the row COUNT, so a poll that brought nothing new cannot
   *   move the viewport at all. A poll that *did* bring something new and was
   *   read while scrolled up leaves the position alone; the row is there when
   *   they come back down.
   */


  /**
   * Ask the open conversation to reveal one message.
   *
   * The in-room transcript search is cleared first: it can hide the very row
   * being jumped to, and a jump that landed on "could not be located" because a
   * filter hid it would be a false report.
   */
  const requestJump = (target: SearchTarget, messageId: string) => {
    setRoomSearch("");
    setJumpTarget({ target, messageId });
  };
  /** The transcript is done with the request: revealed, or reported missing. */
  const clearJumpTarget = () => setJumpTarget(null);

  // A jump belongs to the conversation it was requested for. Navigating away
  // drops it, so returning to that room later cannot scroll it unexpectedly.
  // Adjusted during render (React's "state from props" pattern) instead of in
  // an effect, so a stale target never reaches a commit.
  const [jumpSelection, setJumpSelection] = useState(sel);
  if (jumpSelection !== sel) {
    setJumpSelection(sel);
    if (jumpTarget && !targetIsOpen(jumpTarget.target, sel)) setJumpTarget(null);
  }


  /** Open the conversation `delta` steps from the open one, in list order. */
  const stepOpenConversation = (delta: 1 | -1) => {
    const targetId = stepConversation(
      scopedConvs.map((c) => c.id),
      activeConvId,
      delta,
    );
    if (!targetId) return;
    const target = allConvs.find((c) => c.id === targetId);
    if (target) openConversation(target);
  };

  /**
   * The one keyboard dispatcher.
   *
   * `resolveShortcut` decides the action from the context; the switch below is
   * the only place an action becomes a call. The ref carries the latest
   * handlers so the window listener is installed once instead of being
   * re-subscribed on every keystroke.
   */
  const shortcutRef = useRef<{
    context: Omit<ShortcutContext, "inEditable">;
    run: (action: ShortcutAction) => void;
  }>({
    context: {
      searchActive: false,
      railSheetOpen: false,
      composerHasText: false,
      mentionPaletteOpen: false,
    },
    run: () => undefined,
  });
  // Synced after commit (never during render) so the once-installed window
  // listener below always dispatches against the latest handlers and context.
  useEffect(() => {
    shortcutRef.current = {
      context: {
        searchActive,
        railSheetOpen: showDetails && !railWide,
        composerHasText: draft.trim().length > 0,
        mentionPaletteOpen: mentionRows.length > 0,
      },
      run: (action) => {
        switch (action) {
          case "open-room-switcher":
            setSwitcherOpen(true);
            break;
          case "focus-composer":
            composerRef.current?.focus();
            break;
          case "previous-conversation":
            stepOpenConversation(-1);
            break;
          case "next-conversation":
            stepOpenConversation(1);
            break;
          case "close-search":
            exitSearch();
            break;
          case "close-context-rail":
            setShowDetails(false);
            break;
          case "clear-composer":
            setDraft("");
            break;
          case "show-shortcut-help":
            setShortcutsOpen((open) => !open);
            break;
        }
      },
    };
  });
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      // A modal owns the keyboard: its trap handles Escape, and a chord behind
      // it must not mount a second overlay.
      if (hasOpenOverlay()) return;
      const focus = document.activeElement;
      const inEditable = isEditableFocus(
        focus instanceof HTMLElement ? focus : null,
      );
      // Escape belongs to the focused field unless that field is the composer:
      // the room search and the inline editor dismiss themselves and must not
      // also clear the draft through this map.
      if (
        event.key === "Escape" &&
        fieldOwnsEscape(inEditable, focus === composerRef.current)
      ) {
        return;
      }
      const action = resolveShortcut(event, {
        ...shortcutRef.current.context,
        inEditable,
      });
      if (!action) return;
      event.preventDefault();
      shortcutRef.current.run(action);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  return {
    props,
    clearJumpTarget,
    collapsed,
    composerRef,
    createTemplate,
    creatingRoom,
    error,
    filter,
    groupsTab,
    jumpTarget,
    layout,
    listIsSheet,
    listSheetOpen,
    live,
    newGroup,
    newGroupCompany,
    newGroupParent,
    newGroupProject,
    onCreateSubgroup,
    onMergeSubgroups,
    railTab,
    railWide,
    requestJump,
    ...sse,
    ...activity,
    ...pollApi.exposed,
    ...presence,
    ...list,
    roomSearch,
    scope,
    search,
    setListSheetOpen,
    setShortcutsOpen,
    setSwitcherOpen,
    shortcutsOpen,
    switcherOpen,
    sel,
    setScope,
    setCollapsed,
    setCreateTemplate,
    setCreatingRoom,
    setError,
    setFilter,
    setGroupsTab,
    setLive,
    setNewGroup,
    setNewGroupCompany,
    setNewGroupParent,
    setNewGroupProject,
    setRailTab,
    setRoomSearch,
    setSearch,
    setSel,
    setShowDetails,
    setShowNewGroup,
    setSubgroupFor,
    setTemplates,
    showDetails,
    showNewGroup,
    subgroupFor,
    templates,
  };
}

/** Every state, read, handler and derivation the workspace panels share. */
export type MessagesModel = ReturnType<typeof useMessagesWorkspace>;
