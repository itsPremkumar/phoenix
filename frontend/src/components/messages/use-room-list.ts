"use client";

// The Messages inbox and open-room model: the list reads, the conversation
// rows, the attention/filter/search derivations and the active conversation's
// metadata.
//
// Moved verbatim out of `useMessagesWorkspace`, which composes it with the
// presence, activity, poll and stream hooks. Every block below is the original
// code; only the enclosing function and its inputs are new.

import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  useRef,
  type Dispatch,
  type SetStateAction,
} from "react";
import {
  listRooms,
  getRoom,
  listDmThreads,
  groupTree,
  unreadCount,
  markSeen,
  markRoomMessageRead,
  postToRoom,
  setRoomTyping,
  ensureRosterAgent,
  editRoomMessage,
  deleteRoomMessage,
  reactToRoomMessage,
  forwardRoomMessage,
  MESSAGE_KINDS,
  DM_MESSAGE_KINDS,
  type ChatMsg,
  type DmThread,
  type MemberPresence,
  type TreeNode,
  OPERATOR,
} from "@/lib/comm";
import { listCompanies, type CompanySummary } from "@/lib/company";
import { listProjects, type Project } from "@/lib/projects";
import { botFaceDataUrl } from "@/lib/bot-face";
import { rosterBuckets } from "@/lib/groups-tree";
import { boundedRecord, DEFAULT_ROOM_CACHE_LIMIT } from "@/lib/bounded-cache";
import { fetchRoster, sendAgentMessage } from "@/lib/inbox";
import { fetchBots } from "@/lib/bots";
import {
  type MentionAgent,
  type MentionRow,
  findMentionAtCaret,
  filterMentionRows,
  countMentionTokens,
  parseMentions,
  rosterHandles,
  departmentRoleIndex,
  applyMention,
  buildMentionRows,
} from "@/lib/agent-mentions";
import { mentionSections } from "@/lib/mention-palette";
import { previewMentions, type MentionPreviewResponse } from "@/lib/groups-profile";
import { useAsyncRead } from "@/lib/use-async-read";
import { runCouncil, type CouncilStrategy } from "@/lib/deliberation";
import { clockTime, dayLabel as sharedDayLabel } from "@/lib/time";
import {
  isInboundToUser,
  reReadRoomState,
  type RoomReadState,
} from "@/lib/messages-view";
import { orgEvents } from "@/lib/teamops";
import { asList, errMsg, get } from "@/lib/http";
import { followVisibility } from "@/lib/visibility";
import {
  searchFailureReason,
  searchWorkspace,
  type SearchableMessage,
  type SearchableRoom,
} from "./search";
import {
  attentionOf,
  inboxSections,
  matchesInboxFilter,
  matchesScope,
  resolveUnread,
  INBOX_FILTERS,
  INBOX_SCOPES,
  type AttentionKind,
  type InboxFilter,
  type InboxItem,
  type InboxScope,
} from "./inbox";
import { resolvePresence } from "./roster";
import type { Conv, Filter, Selection } from "./types";
import { isPlainArrow } from "./keymap";
import type { RoomPresence } from "./use-room-presence";
import type { RoomActivityApi } from "./use-room-activity";

/** The shell props the list reads. */
export interface RoomListProps {
  threadId: string | null;
  openRoomRequest?: { name: string; nonce: number } | null;
  onOpenRoomRequestHandled?: () => void;
}

/** The workspace values the list model reads and writes. */
export interface RoomListInput {
  props: RoomListProps;
  /** The open conversation, shared with the other hooks. */
  sel: Selection | null;
  setSel: Dispatch<SetStateAction<Selection | null>>;
  /** The workspace's one error line. */
  error: string | null;
  setError: (reason: string | null) => void;
  /** The inbox's filter, scope and search text, owned by the shell's controls. */
  filter: Filter;
  scope: InboxScope;
  search: string;
  roomSearch: string;
  setFilter: (next: Filter) => void;
  setSearch: (value: string) => void;
  /** Whether live polling is on; the 10s refresh follows the window when it is. */
  live: boolean;
  setListSheetOpen: (open: boolean) => void;
  presence: RoomPresence;
  activity: RoomActivityApi;
}

/** The inbox and open-room model the workspace panels share. */
export function useRoomList({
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
}: RoomListInput) {
  const {
    membersByRoom,
    membersError,
    rosters,
    rosterErrors,
    loadMembers,
  } = presence;
  const { activityByRoom, loadActivity } = activity;

/**
 * The legacy `Filter` value each inbox chip means.
 *
 * The inbox's five chips are a lens over the workspace's existing filter
 * vocabulary - A2A is the `direct` mailbox, and A→U is already `a2u` - so no
 * rule is stated twice.
 */
const INBOX_TO_FILTER: Record<InboxFilter, Filter> = {
  "needs-you": "needs-you",
  unread: "unread",
  a2a: "direct",
  a2u: "a2u",
  all: "all",
};

/** The inbox chip matching a legacy filter, when one does. */
const FILTER_TO_INBOX: Partial<Record<Filter, InboxFilter>> = {
  "needs-you": "needs-you",
  unread: "unread",
  direct: "a2a",
  a2u: "a2u",
  all: "all",
};

/** One organized row: the attention model's fields plus its conversation. */
interface InboxRow extends InboxItem {
  conv: Conv;
}

  const [rooms, setRooms] = useState<
    Array<{ name: string; members: string[]; status: string }>
  >([]);
  const [dms, setDms] = useState<DmThread[]>([]);
  const [roomMsgs, setRoomMsgs] = useState<Record<string, ChatMsg[]>>({});
  const [roster, setRoster] = useState<
    Array<{
      name: string;
      role: string;
      status: string;
      display_name?: string | null;
      department?: string | null;
      avatar?: string | null;
      model?: string | null;
      capabilities?: string[];
    }>
  >([]);

  const [events, setEvents] = useState<Array<Record<string, unknown>>>([]);
  // Per-list fetch-failure flags: every list surfaces its own failure instead
  // of collapsing into an empty list that reads as "you have nothing here".
  const [roomsError, setRoomsError] = useState<string | null>(null);
  const [dmsError, setDmsError] = useState<string | null>(null);
  const [rosterError, setRosterError] = useState<string | null>(null);
  const [eventsError, setEventsError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const [roomRead, setRoomRead] = useState<RoomReadState | null>(null);
  const [roomReadError, setRoomReadError] = useState<string | null>(null);

  /** The real company portfolio; a failed read is shown, never faked as empty. */
  const [groupCompanies, setGroupCompanies] = useState<CompanySummary[]>([]);
  const [groupCompaniesNote, setGroupCompaniesNote] = useState<string | null>(null);
  /** The real project list for the scope picker. */
  const [groupProjects, setGroupProjects] = useState<Project[]>([]);
  const [groupProjectsNote, setGroupProjectsNote] = useState<string | null>(null);

  /* ── Nested groups ── */
  /** The whole forest. A failed read leaves it empty and sets `treeError`. */
  const [tree, setTree] = useState<TreeNode[]>([]);
  const [treeError, setTreeError] = useState<string | null>(null);

  /**
   * Profile pictures, read from `/bots` — NOT from the thread roster.
   *
   * The two roster reads disagree about scope: `/threads/{id}/agent-messages/
   * roster` lists only the agents registered inside THIS conversation (after a
   * restart it is a single `lead_agent`) and carries no `avatar` field at all,
   * while the profile picture lives on the bot profile. Reading avatars from
   * the thread roster is therefore how a bot with a real avatar rendered as
   * bare initials: the answer existed, just in the other endpoint.
   *
   * `null` means "not read yet" and a failed read keeps the map empty, which
   * renders initials — the honest fallback, never a placeholder portrait.
   */
  // The transform (and the failure fallback) stay inside the load, exactly as
  // the hand-rolled effect had them: a failed read resolves to a fresh `{}`
  // created once at settle time — the same object identity `setBotAvatars({})`
  // produced — so `avatarByName`'s memo deps see the same values as before.
  // Deriving `{}` at render instead would mint a new object on every render
  // and bust that memo each time. Cancellation still applies at settle time
  // inside the hook, so a superseded failure is swallowed just as before.
  const { read: botAvatarsRead } = useAsyncRead<Record<string, string>>({
    load: async () => {
      try {
        const bots = await fetchBots();
        const map: Record<string, string> = {};
        bots.forEach((b) => {
          const a = typeof b.avatar === "string" ? b.avatar.trim() : "";
          if (a) map[b.name] = a;
        });
        return map;
      } catch {
        // A failed avatar read must not blank the conversations: the initials
        // fallback is the honest answer, so the failure is simply not applied.
        return {};
      }
    },
  });
  const botAvatars = botAvatarsRead.state === "ok" ? botAvatarsRead.value : null;

  const avatarByName = useMemo(() => {
    const map: Record<string, string> = {};
    Object.entries(botAvatars ?? {}).forEach(([k, v]) => {
      if (v) map[k] = v;
    });
    // The thread roster may also carry an avatar; it only fills gaps the bot
    // profiles left, so a bot profile is never overridden by a thinner read.
    roster.forEach((r) => {
      const a = r.avatar ? String(r.avatar) : "";
      if (a && !map[r.name]) map[r.name] = a;
    });
    // Every bot gets a deterministic generated face as the last fallback, so
    // a roster never renders bare initials where a face could be (B3).
    Object.keys(botAvatars ?? {}).forEach((name) => {
      if (!map[name]) map[name] = botFaceDataUrl(name);
    });
    return map;
  }, [botAvatars, roster]);

  const load = useCallback(async (quiet = false) => {
    if (!quiet) setLoading(true);
    setError(null);
    try {
      // Each list settles independently: one failed fetch flags only that
      // list as unavailable — never a silent empty array.
      const [roomsRes, eventsRes, treeRes] = await Promise.allSettled([
        listRooms(),
        orgEvents(15),
        groupTree(),
      ]);
      if (treeRes.status === "fulfilled") {
        setTree(treeRes.value);
        setTreeError(null);
      } else {
        // The forest is what makes subgroups visible at all, so a failed read
        // is surfaced rather than leaving the sidebar looking like every group
        // is a leaf.
        setTreeError(errMsg(treeRes.reason));
      }
      if (roomsRes.status === "fulfilled") {
        setRooms(roomsRes.value);
        setRoomsError(null);
      } else {
        setRoomsError(errMsg(roomsRes.reason));
      }
      if (eventsRes.status === "fulfilled") {
        setEvents(eventsRes.value);
        setEventsError(null);
      } else {
        setEventsError(errMsg(eventsRes.reason));
      }
      let tid = props.threadId;
      if (!tid) {
        try {
          const thrRes = await get<Record<string, unknown>>("/threads");
          const list = asList(thrRes, ["data", "threads"]);
          if (list.length > 0 && (list[0] as Record<string, unknown>)?.["id"]) {
            tid = String((list[0] as Record<string, unknown>)["id"]);
          }
        } catch {
          tid = "default";
        }
      }
      if (tid) {
        const [dmsRes, rosterRes] = await Promise.allSettled([
          listDmThreads(tid),
          fetchRoster(tid),
        ]);
        if (dmsRes.status === "fulfilled") {
          setDms(dmsRes.value);
          setDmsError(null);
        } else {
          setDmsError(errMsg(dmsRes.reason));
        }
        if (rosterRes.status === "fulfilled") {
          setRoster(rosterRes.value);
          setRosterError(null);
        } else {
          setRosterError(errMsg(rosterRes.reason));
        }
      } else {
        setDms([]);
        setRoster([]);
        setDmsError(null);
        setRosterError(null);
      }
    } catch (e) {
      if (!quiet) setError(errMsg(e));
    } finally {
      if (!quiet) setLoading(false);
    }
  }, [props.threadId, setError]);

  // External sync: a thread change invalidates the previous thread's room
  // state, and the fresh read comes from the Gateway (no render-time
  // equivalent). The invalidation itself is a prop-change reset, so it is
  // adjusted during render instead of in the effect.
  const [readThreadId, setReadThreadId] = useState(props.threadId);
  if (readThreadId !== props.threadId) {
    setReadThreadId(props.threadId);
    setSel(null);
    setRoomMsgs({});
    setRoomRead(null);
    setRoomReadError(null);
  }
  // External sync: the initial and thread-change read comes from the Gateway;
  // the loading/error writes are that read's lifecycle, not derived state.
  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    const onRefresh = () => {
      if (live) void load(true);
    };
    window.addEventListener("phoenix:workspace-refresh", onRefresh);
    // The 10s workspace poll follows the window: a hidden tab cannot show its
    // result, so the interval is paused there and one immediate quiet read
    // catches up the moment it is shown again.
    const stopPolling = live
      ? followVisibility(
          () => window.setInterval(() => void load(true), 10000),
          () => void load(true),
        )
      : null;
    return () => {
      stopPolling?.();
      window.removeEventListener("phoenix:workspace-refresh", onRefresh);
    };
  }, [live, load]);

  const openRoom = useCallback(async (name: string) => {
    // Re-opening the room already on screen is a re-read, not a new
    // selection. Replacing `sel` with a fresh object tore down the room's SSE
    // effect and resubscribed it, and that subscription's first open reloaded
    // the room again - a subscription that re-created itself forever.
    setSel((prev) =>
      prev && prev.kind === "group" && prev.name === name
        ? prev
        : { kind: "group", name },
    );
    // A live event re-reads the room already on screen. Resetting the read to
    // "loading" unmounted the transcript and its scroll position on every
    // message, so an already-readable room keeps its state until the re-read
    // settles (a failed re-read still reports its failure).
    setRoomRead((prev) => reReadRoomState(prev, name));
    setRoomReadError(null);
    // The open room is never the evicted one: re-touch its cached entry on
    // selection, so the LRU order puts it newest even when this read is slow
    // or fails and a later room insert has to choose an entry to drop.
    setRoomMsgs((prev) => {
      const cached = prev[name];
      return cached === undefined
        ? prev
        : boundedRecord(prev, name, cached, DEFAULT_ROOM_CACHE_LIMIT);
    });
    // The roster is fetched alongside the transcript, and settles on its own:
    // a failed member read must not blank a room whose messages arrived fine.
    void loadMembers(name);
    try {
      const room = await getRoom(name);
      setRoomMsgs((prev) =>
        boundedRecord(prev, name, room.messages, DEFAULT_ROOM_CACHE_LIMIT),
      );
      setRoomRead({ name, state: "ok" });
      // Read receipts are not written here: the gated effect below owns them,
      // so an SSE-driven re-read while the tab is hidden or the reader is
      // scrolled up cannot claim the newest message was seen.
    } catch (e) {
      // A failed read is NOT an empty room, and it is not a quiet one either.
      setRoomRead({ name, state: "failed" });
      setRoomReadError(errMsg(e));
      setError(errMsg(e));
    }
  }, [loadMembers, setError, setSel]);

  /**
   * Open the room another surface asked for, then acknowledge it.
   *
   * The nonce is what makes this an event rather than a mirror of state: a
   * project hub asking for the room already on screen is still a deliberate
   * re-read, and the acknowledgement is what stops the request from re-firing
   * on every later mount of this view — which would silently yank the operator
   * out of whatever room they had since opened.
   */
  // External sync: the parent's request triggers a Gateway room read
  // (openRoom). It is an event carrying a nonce, not renderable state, so it
  // stays an effect (the parent owns the request setter); the selection writes
  // are the request's effect, not derived render state.
  const openRoomRequest = props.openRoomRequest;
  const onOpenRoomRequestHandled = props.onOpenRoomRequestHandled;
  useEffect(() => {
    if (!openRoomRequest) return;
    void openRoom(openRoomRequest.name);
    onOpenRoomRequestHandled?.();
  }, [openRoomRequest, onOpenRoomRequestHandled, openRoom]);

  // Companies for the new-group scope picker. A failed read is disclosed in
  // the select's hint so an empty list is never mistaken for "no companies".
  useEffect(() => {
    void listCompanies()
      .then((rows) => {
        setGroupCompanies(rows);
        setGroupCompaniesNote(null);
      })
      .catch((error) => setGroupCompaniesNote(errMsg(error)));
  }, []);

  useEffect(() => {
    void listProjects()
      .then((rows) => {
        setGroupProjects(rows);
        setGroupProjectsNote(null);
      })
      .catch((error) => setGroupProjectsNote(errMsg(error)));
  }, []);

  const openDm = (peer: string, messages: ChatMsg[]) => {
    setSel({ kind: "dm", peer });
    markSeen(`dm:${peer}`, messages);
  };

  /**
   * Open one inbox row.
   *
   * The one path the conversation row, the room switcher and the
   * Alt+Arrow chords all take, so a room opens the same way however it was
   * chosen. Leaving search is part of opening: the query narrowed the list,
   * and the conversation it led to is what should be on screen.
   */
  const openConversation = (conv: Conv) => {
    exitSearch();
    // At 768-1023 the inbox is a sheet over the conversation: picking a row
    // is the end of that sheet's job.
    setListSheetOpen(false);
    if (conv.kind === "group") {
      void openRoom(conv.title.slice(2));
      return;
    }
    openDm(conv.title, dms.find((d) => d.id === conv.id)?.messages ?? []);
  };

  /**
   * Where each room sits: its project, that project's company, and its
   * lifecycle state.
   *
   * All three come from reads the workspace already makes (the group forest
   * and the project list), so the scope chips are views of existing lists -
   * never a second index with its own truth.
   */
  const roomScopes = useMemo(() => {
    const projectByRoom: Record<string, string | null> = {};
    const stateByRoom: Record<string, string | null> = {};
    for (const node of tree) {
      projectByRoom[node.name] = node.project_id;
      stateByRoom[node.name] = node.scope?.state ?? null;
    }
    const companyByProject: Record<string, string> = {};
    for (const project of groupProjects) {
      if (project.company_id) companyByProject[project.id] = project.company_id;
    }
    return { projectByRoom, stateByRoom, companyByProject };
  }, [tree, groupProjects]);

  /**
   * Every conversation, newest first — BEFORE the filter and the search.
   *
   * Split from the visible list on purpose: a chip that counts the rows left on
   * screen reports the same number for every chip (whatever the current one
   * spared), so its count would be a restatement of the selection rather than a
   * claim about the inbox. `allConvs` is what each chip is counting.
   */
  const allConvs: Conv[] = useMemo(() => {
    const list: Conv[] = rooms.map((r) => {
      // `roomMsgs` is only filled for rooms the operator has OPENED, so an
      // unopened room's history has never been read. The row used to say "No
      // messages yet" for it — a claim about the room — and carry no time, so
      // the whole list was blank and unsortable. It now says the history has
      // not been read yet, which is what is actually true.
      const read = Object.hasOwn(roomMsgs, r.name);
      const msgs = read ? roomMsgs[r.name] : null;
      const safeMsgs = Array.isArray(msgs) ? msgs : [];
      const last = safeMsgs.length > 0 ? safeMsgs[safeMsgs.length - 1] : null;
      const members = Array.isArray(r.members) ? r.members : [];
      // Unread is only measured once the history was read. An unread room
      // carries no count at all - not a zero, which would say "all read".
      const unreadMeasured = read && Array.isArray(msgs);
      const projectId = roomScopes.projectByRoom[r.name] ?? null;
      return {
        id: `group:${r.name}`,
        kind: "group" as const,
        title: `# ${r.name}`,
        subtitle: `${members.length} members${r.status ? ` • ${r.status}` : ""}`,
        lastText: !read
          ? "History not read yet — open the room"
          : last
            ? `${last.sender}: ${last.content.slice(0, 80)}`
            : "No messages yet",
        lastAt: last?.at ?? null,
        unread: unreadMeasured ? unreadCount(`group:${r.name}`, safeMsgs) : 0,
        unreadReported: unreadMeasured,
        projectId,
        companyId: projectId
          ? (roomScopes.companyByProject[projectId] ?? null)
          : null,
        scopeState: roomScopes.stateByRoom[r.name] ?? null,
        members: members,
      };
    });
    for (const d of dms) {
      const dMessages = Array.isArray(d?.messages) ? d.messages : [];
      const last = dMessages.length > 0 ? dMessages[dMessages.length - 1] : null;
      list.push({
        id: d.id,
        kind: "dm" as const,
        title: d.peer,
        subtitle:
          roster.find((x) => x.name === d.peer)?.status || "direct thread",
        lastText: last ? last.content.slice(0, 80) : "No messages yet",
        lastAt: last?.at ?? null,
        unread: unreadCount(d.id, dMessages),
        // The DM mailbox is loaded whole, so its count is measured.
        unreadReported: true,
        members: [OPERATOR, d.peer],
      });
    }
    return list.sort((a, b) => (b.lastAt || "").localeCompare(a.lastAt || ""));
  }, [rooms, dms, roomMsgs, roster, roomScopes]);

  /**
   * The organizer's view of one conversation, from reads already made.
   *
   * It adds no read of its own: messages come from the loaded room/thread
   * lists, activity and presence from the per-room reads, and the scope fields
   * from the group forest. An unread count that was never measured becomes
   * `null` here - the one place that translation happens.
   */
  const inboxItem = useCallback((c: Conv): InboxItem => {
    const room = c.kind === "group" ? c.title.slice(2) : null;
    const messages: ChatMsg[] =
      c.kind === "group"
        ? (roomMsgs[c.title.slice(2)] ?? [])
        : (dms.find((d) => d.id === c.id)?.messages ?? []);
    return {
      id: c.id,
      kind: c.kind,
      messages,
      unread: resolveUnread({
        count: c.unread,
        reported: c.unreadReported !== false,
      }).count,
      projectId: c.projectId ?? null,
      companyId: c.companyId ?? null,
      scopeState: c.scopeState ?? null,
      activity: room
        ? (activityByRoom[room]?.agents.map((a) => a.activity) ?? null)
        : null,
      presence: room ? (membersByRoom[room]?.map((m) => m.state) ?? null) : null,
    };
  }, [roomMsgs, dms, activityByRoom, membersByRoom]);

  /**
   * Every conversation's attention, derived once.
   *
   * The list rows, the section assignment and the open room's header all read
   * this map; none of them classifies a status again.
   */
  const attentionByConv = useMemo(() => {
    const map: Record<string, AttentionKind | null> = {};
    for (const c of allConvs) map[c.id] = attentionOf(inboxItem(c), OPERATOR);
    return map;
    // `inboxItem` reads these; `allConvs` already carries the room scope.
  }, [allConvs, inboxItem]);

  /**
   * Every message the workspace has actually loaded, in one searchable shape.
   *
   * Room history only exists for rooms that were opened; DM threads are
   * loaded whole. The search panel discloses the rooms left out instead of
   * letting the loaded set read as the whole workspace.
   */
  const searchableMessages = useMemo<SearchableMessage[]>(() => {
    const list: SearchableMessage[] = [];
    for (const [room, msgs] of Object.entries(roomMsgs)) {
      for (const m of msgs) {
        if (m.deleted) continue;
        list.push({
          id: m.id,
          place: `# ${room}`,
          sender: m.sender,
          content: m.content,
          at: m.at ?? null,
          target: { kind: "group", name: room },
        });
      }
    }
    for (const thread of dms) {
      const msgs = Array.isArray(thread.messages) ? thread.messages : [];
      for (const m of msgs) {
        if (m.deleted) continue;
        list.push({
          id: m.id,
          place: thread.peer,
          sender: m.sender,
          content: m.content,
          at: m.at ?? null,
          target: { kind: "dm", peer: thread.peer },
        });
      }
    }
    return list;
  }, [roomMsgs, dms]);

  /** The rooms the results panel can match by name or member. */
  const searchableRooms = useMemo<SearchableRoom[]>(
    () =>
      rooms.map((r) => ({
        id: `group:${r.name}`,
        name: r.name,
        members: Array.isArray(r.members) ? r.members : [],
      })),
    [rooms],
  );

  /** The shared search narrowing: title or last line, case-insensitive. */
  const matchesQuery = useCallback((c: Conv, q: string): boolean =>
    !q || `${c.title} ${c.lastText}`.toLowerCase().includes(q), []);

  /**
   * Does one conversation pass one filter (plus the shared search text)?
   *
   * The single rule the chips count with and the list renders with — two copies
   * would let a chip claim `4` over a list of three. `f` is the filter being
   * *asked about*, not necessarily the active one, because each chip counts
   * what it would show if it were pressed.
   */
  const matchesFilter = useCallback((c: Conv, f: Filter, q: string): boolean => {
    if (f === "groups" && c.kind !== "group") return false;
    if (f === "needs-you") {
      // The attention family that asks for a decision, an answer or a failure
      // read - the same model the rows, the sections and the header render.
      const kind = attentionByConv[c.id] ?? null;
      if (kind !== "approval" && kind !== "input" && kind !== "failure")
        return false;
    }
    if (f === "direct" && c.kind !== "dm") return false;
    if (
      f === "unread" &&
      !resolveUnread({ count: c.unread, reported: c.unreadReported !== false })
        .hasUnread
    )
      return false;
    if (f === "a2u") {
      // The A→U direction only. A mailbox holds what its agent sent to you
      // *and* what it sent to other agents, so this asks the loaded rows who
      // each one was addressed to — never the sender alone, which would count
      // an `architect → docs-writer` handoff as mail to the operator.
      if (c.kind !== "dm") return false;
      const msgs = dms.find((d) => d.id === c.id)?.messages;
      if (!msgs || !isInboundToUser(msgs, OPERATOR)) return false;
    }
    if (f === "decisions" || f === "blockers") {
      // Only rooms whose history has actually been READ can be searched
      // for a decision or a blocker. Filtering on `roomMsgs[...] || []`
      // silently dropped every unopened room, so the filter answered "no
      // decisions" for a workspace full of them. The unsearchable rooms are
      // named instead of being treated as clean.
      const msgs =
        c.kind === "group"
          ? roomMsgs[c.title.slice(2)]
          : dms.find((d) => d.id === c.id)?.messages;
      if (!msgs) return false;
      const want =
        f === "decisions" ? ["decision"] : ["blocker", "warning", "escalation"];
      if (!msgs.some((m) => want.includes(m.kind))) return false;
    }
    if (q && !matchesQuery(c, q)) return false;
    return true;
  }, [attentionByConv, dms, roomMsgs, matchesQuery]);

  const query = search.trim().toLowerCase();
  /**
   * Search is a mode: a non-empty query puts the results panel in the
   * conversation body's place (see the shell). The inbox list keeps narrowing
   * by the same query exactly as before.
   */
  const searchActive = query.length > 0;
  const searchHits = useMemo(
    () =>
      searchWorkspace(
        { messages: searchableMessages, rooms: searchableRooms },
        query,
      ),
    [searchableMessages, searchableRooms, query],
  );
  /** Rooms whose history was never opened, so message search cannot see them. */
  const searchUnreadRooms = useMemo(
    () =>
      rooms
        .filter((r) => !Object.hasOwn(roomMsgs, r.name))
        .map((r) => r.name),
    [rooms, roomMsgs],
  );
  /**
   * What the results panel must report instead of results.
   *
   * Every source is attributed when it actually failed. The workspace
   * error is the last resort.
   */
  const searchError = searchFailureReason({
    roomsError,
    dmsError,
    error,
  });
  /** Leave search mode: the mode IS the query, so clearing it is the exit. */
  const exitSearch = () => setSearch("");
  /** Escape in either search field clears the query and leaves the mode. */
  const onSearchKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape" && search) {
      e.preventDefault();
      exitSearch();
    }
  };

  /** The rows actually on screen: the active filter plus the search text. */
  const convs = allConvs.filter((c) => matchesFilter(c, filter, query));
  /** The same rows narrowed by the active scope: the second chip row. */
  const scopedConvs = convs.filter((c) => matchesScope(inboxItem(c), scope));
  /**
   * The inbox's attention-ordered sections.
   *
   * Every row carries its conversation, so a section renders the same row the
   * flat list used to. Empty sections are kept here and dropped by
   * `orderedSections` at render time.
   */
  const inboxBuckets = inboxSections(
    scopedConvs.map((c): InboxRow => ({ ...inboxItem(c), conv: c })),
    OPERATOR,
  );
  /** room name -> measured unread, for the tree rows; an unopened room carries no badge. */
  const unreadByRoom: Record<string, number> = {};
  for (const c of allConvs) {
    if (c.kind !== "group") continue;
    const unread = resolveUnread({
      count: c.unread,
      reported: c.unreadReported !== false,
    });
    // An unreported count is absent from the map, not a measured zero.
    if (unread.count !== null) unreadByRoom[c.title.slice(2)] = unread.count;
  }

  /**
   * What each chip would show under the current search — measured, not guessed.
   * `all` counts every row the search leaves, so it also reads as the denominator.
   */
  const chipCounts = useMemo(() => {
    const counts = {} as Record<Filter, number>;
    for (const f of [
      "all",
      "unread",
      "groups",
      "direct",
      "a2u",
      "decisions",
      "blockers",
    ] as Filter[]) {
      counts[f] = allConvs.filter((c) => matchesFilter(c, f, query)).length;
    }
    return counts;
    // `matchesFilter` closes over roomMsgs/dms, which are allConvs' own deps.
  }, [allConvs, query, matchesFilter]);

  /**
   * What each chip of the top filter bar would show.
   *
   * The two rows compose, so each chip is counted with the OTHER row's
   * current choice applied: a Where chip counts rows the active Focus
   * leaves, a Focus chip counts rows the active Where leaves. That is what
   * pressing it would actually show - the separate `chipCounts` /
   * `scopeCounts` maps above each assume the other dimension is unset.
   */
  const filterBarCounts = useMemo(() => {
    const where = {} as Record<InboxScope, number>;
    for (const s of INBOX_SCOPES) {
      where[s] = allConvs.filter(
        (c) => matchesScope(inboxItem(c), s) && matchesFilter(c, filter, query),
      ).length;
    }
    const focus = {} as Record<Filter, number>;
    for (const f of [
      "all",
      "unread",
      "needs-you",
      // The A2A chip's key is the workspace's wire word for the direct
      // mailbox; the copy is "A2A" (see FILTER_LABELS).
      "direct",
      "a2u",
      "decisions",
      "blockers",
    ] as Filter[]) {
      focus[f] = allConvs.filter(
        (c) => matchesFilter(c, f, query) && matchesScope(inboxItem(c), scope),
      ).length;
    }
    return { where, focus };
  }, [
    allConvs, 
    filter, 
    scope, 
    query, matchesFilter, inboxItem
  ]);

  /** What each scope chip would show under the active filter and search. */
  const scopeCounts = useMemo(() => {
    const counts = {} as Record<InboxScope, number>;
    for (const s of INBOX_SCOPES) {
      counts[s] = allConvs.filter(
        (c) => matchesScope(inboxItem(c), s) && matchesFilter(c, filter, query),
      ).length;
    }
    return counts;
  }, [
    allConvs, 
    filter, 
    query, matchesFilter, inboxItem
  ]);

  /** What each filter chip would show under the active scope and search. */
  const inboxFilterCounts = useMemo(() => {
    const counts = {} as Record<InboxFilter, number>;
    for (const f of INBOX_FILTERS) {
      counts[f] = allConvs.filter((c) => {
        const row = inboxItem(c);
        return (
          matchesScope(row, scope) &&
          matchesInboxFilter(row, f, OPERATOR) &&
          matchesQuery(c, query)
        );
      }).length;
    }
    return counts;
  }, [
    allConvs, 
    scope, 
    query, matchesQuery, inboxItem
  ]);

  /** The inbox chip matching the active legacy filter, when one does. */
  const inboxFilter = FILTER_TO_INBOX[filter] ?? null;
  const setInboxFilter = (next: InboxFilter) => setFilter(INBOX_TO_FILTER[next]);

  const roomMsgList: ChatMsg[] = useMemo(
    () =>
      sel
        ? sel.kind === "group"
          ? roomMsgs[sel.name] || []
          : dms.find((d) => d.peer === sel.peer)?.messages || []
        : [],
    [sel, roomMsgs, dms],
  );

  /** Transcript search: the open conversation narrowed by the search box. */
  const activeMsgs: ChatMsg[] = useMemo(() => {
    const q = roomSearch.trim().toLowerCase();
    if (!q) return roomMsgList;
    return roomMsgList.filter((m) => {
      return `${m.content ?? ""} ${m.sender ?? ""}`.toLowerCase().includes(q);
    });
  }, [roomMsgList, roomSearch]);

  const activeTitle = sel
    ? sel.kind === "group"
      ? `# ${sel.name}`
      : sel.peer
    : "";
  const activeMembers = sel
    ? sel.kind === "group"
      ? rooms.find((r) => r.name === sel.name)?.members || []
      : [OPERATOR, sel.peer]
    : [];

  /**
   * The open conversation's row id, derived from the selection.
   *
   * Selection is by id, never by row index: the list is filtered, grouped and
   * re-sorted, so a position says nothing about which conversation is open.
   * A DM's row id is whatever `listDmThreads` returned, so it is looked up
   * rather than re-spelled as `dm:<peer>`; the fallback keeps the old spelling
   * for a thread the list has not loaded.
   */
  const activeConvId = sel
    ? sel.kind === "group"
      ? `group:${sel.name}`
      : (dms.find((d) => d.peer === sel.peer)?.id ?? `dm:${sel.peer}`)
    : null;
  /** The open conversation's attention, from the same map every row reads. */
  const activeAttention =
    activeConvId !== null ? (attentionByConv[activeConvId] ?? null) : null;
  /**
   * The open conversation's row, and the project/company it is bound to.
   *
   * The header's context chips and the composer's Attach context menu read the
   * same three values, so a binding is named the same way in both places - and
   * a failed project/company read leaves the chip absent rather than inventing
   * a name.
   */
  const activeConv =
    activeConvId !== null ? (allConvs.find((c) => c.id === activeConvId) ?? null) : null;
  const activeProject =
    activeConv?.projectId
      ? (groupProjects.find((p) => p.id === activeConv.projectId) ?? null)
      : null;
  const activeCompany =
    activeConv?.companyId
      ? (groupCompanies.find((c) => c.company_id === activeConv.companyId) ?? null)
      : null;

  /**
   * The measured roster for the open room.
   *
   * For a group this is the server's own read. For a direct thread there is no
   * room, so the two participants are the whole roster — stated, not inferred
   * from a failed read.
   */
  // The direct counterpart's one roster entry and presence answer, shared by
  // every field the DM's two-member roster states.
  const peerRoster =
    sel && sel.kind !== "group"
      ? roster.find((r) => r.name === sel.peer)
      : undefined;
  const peerPresence = resolvePresence(peerRoster?.status);
  const activePresence: MemberPresence[] = sel
    ? sel.kind === "group"
      ? (membersByRoom[sel.name] ?? [])
      : [
          {
            name: OPERATOR,
            state: "online",
            source: "operator",
            activityAt: null,
            detail: "you",
            role: null,
            displayName: null,
          },
          {
            name: sel.peer,
            state: peerPresence.state,
            source: "agent_roster",
            activityAt: null,
            detail: peerRoster?.status ?? "",
            role: peerRoster?.role ?? null,
            displayName: null,
          },
        ]
    : [];
  const activeMembersError =
    sel?.kind === "group" ? (membersError[sel.name] ?? null) : null;
  /** The split roster for the open group: direct / inherited / rule-matched. */
  const activeRoster =
    sel?.kind === "group" ? (rosters[sel.name] ?? null) : null;
  const activeRosterError =
    sel?.kind === "group" ? (rosterErrors[sel.name] ?? null) : null;
  const activeBuckets = rosterBuckets(
    activeRoster,
    (id) => tree.find((n) => n.room_id === id)?.name ?? id,
  );

  /**
   * Room-specific mention agents for the @ tag palette.
   *
   * In a group room, the palette shows the room's members (with departments
   * for @role:). In a DM, it shows the peer + the global roster (so you can
   * @-tag other agents even in a direct thread).
   *
   * Note: Room members from `listRoomMembers` don't include department/avatar/model
   * fields, so we use sensible defaults. The global roster (from thread-scoped
   * `/agent-messages/roster`) does include these fields.
   */
  const mentionAgents = useMemo<MentionAgent[]>(() => {
    if (!sel) return [];
    if (sel.kind === "group") {
      // Room members with departments for @role: resolution
      // Note: MemberPresence doesn't include department/avatar, so we use defaults
      const members = membersByRoom[sel.name] ?? [];
      return members.map((m) => ({
        handle: m.name,
        displayName: m.displayName ?? m.name,
        role: m.role ?? "Agent",
        department: "general", // Room members don't have department; use default
        status: m.state ?? null,
        avatar: "", // Room members don't have avatar
        model: null,
        capabilities: [],
      }));
    }
    // DM: the peer + global roster (so you can @-tag others)
    const peer = roster.find((r) => r.name === sel.peer);
    const peerAgent: MentionAgent = {
      handle: sel.peer,
      displayName: peer?.display_name ?? sel.peer,
      role: peer?.role ?? "Agent",
      department: peer?.department ?? "general",
      status: peer?.status ?? null,
      avatar: peer?.avatar ?? "",
      model: typeof peer?.model === "string" ? peer.model : null,
      capabilities: Array.isArray(peer?.capabilities) ? peer.capabilities : [],
    };
    // Also include other bots from global roster (excluding the peer)
    const otherAgents = roster
      .filter((b) => b.name !== sel.peer)
      .map((b) => ({
        handle: b.name,
        displayName: b.display_name ?? b.name,
        role: b.role,
        department: b.department ?? "general",
        status: b.status,
        avatar: b.avatar ?? "",
        model: typeof b.model === "string" ? b.model : null,
        capabilities: Array.isArray(b.capabilities) ? b.capabilities : [],
      }));
    return [peerAgent, ...otherAgents];
  }, [sel, membersByRoom, roster]);

  /**
   * The unread badge beside the "Messages" heading.
   *
   * Summed over `allConvs` rather than the filtered rows: pressing "Groups"
   * must not make unread DMs vanish from the workspace total. The sum is the
   * real one and only the *display* is capped by `unreadLabel`, because
   * capping each row at 99 before adding undercounted every room that was
   * genuinely noisy — 3 rooms × 120 unread read as "297" instead of "360".
   */
  const totalUnread = allConvs.reduce((n, c) => n + Math.max(c.unread, 0), 0);

  /** Re-read the open room after a mutation, keeping the message list truthful. */
  const refreshRoom = async (name: string) => {
    await Promise.all([openRoom(name), loadMembers(name), loadActivity(name)]);
  };

  const bottomRef = useRef<HTMLDivElement>(null);

  const lastMsgId =
    sel && sel.kind === "group" ? (roomMsgs[sel.name] ?? []).at(-1)?.id : undefined;

  const transcriptRef = useRef<HTMLDivElement>(null);
  const atBottomRef = useRef(true);
  /**
   * Whether the operator is parked at the newest message, as state.
   *
   * `atBottomRef` answers the same question for the scroll-follow effect, but a
   * read receipt is a side effect: it must re-run when the operator scrolls
   * back down, and only state can trigger that. The two are written together so
   * they can never disagree.
   */
  const [atBottom, setAtBottom] = useState(true);
  /**
   * Whether the page is visible.
   *
   * A hidden tab still receives SSE frames; marking them read would claim the
   * operator saw messages they did not. This is the same three-state read the
   * browser exposes, narrowed to "visible or not".
   */
  const [pageVisible, setPageVisible] = useState(
    () => typeof document === "undefined" || document.visibilityState !== "hidden",
  );
  useEffect(() => {
    const onVisibility = () =>
      setPageVisible(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, []);

  /** Track whether the operator is parked at the newest message. */
  const onTranscriptScroll = () => {
    const el = transcriptRef.current;
    if (!el) return;
    // A tolerance rather than `=== 0`: sub-pixel layout and the smooth-scroll's
    // own easing otherwise leave the last frame reading as "scrolled away" and
    // the next arrival would no longer follow the transcript.
    const bottom = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
    atBottomRef.current = bottom;
    setAtBottom(bottom);
  };

  // The one write of the operator's read receipt. Both the local seen cursor
  // and the durable server receipt move together, and only while the newest
  // message is actually on screen: a visible tab parked at the bottom.
  useEffect(() => {
    if (sel?.kind !== "group" || !lastMsgId) return;
    if (!pageVisible || !atBottom) return;
    markSeen(`group:${sel.name}`, roomMsgs[sel.name]);
    void markRoomMessageRead(sel.name, lastMsgId).catch(() => undefined);
  }, [sel, lastMsgId, pageVisible, atBottom, roomMsgs]);

  // Declared here rather than beside its refs because it reads `activeMsgs`,
  // which is the only place the open room's and the open thread's message
  // lists have been resolved to one array.
  useEffect(() => {
    if (!atBottomRef.current) return;
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
    // `activeMsgs.length` is the trigger on purpose — see the note above. `sel`
    // is what makes switching conversation jump to that room's newest message,
    // which is right even if the operator was parked up in the previous one's
    // history.
  }, []);

  const [draft, setDraft] = useState("");
  const [kind, setKind] = useState<string>("discussion");
  const [sending, setSending] = useState(false);
  /** Caret offset for @ tag palette — tracked explicitly since @ opens mid-sentence. */
  const [caret, setCaret] = useState<number>(0);
  /** Which palette row the arrow keys have highlighted. */
  const [mentionIndex, setMentionIndex] = useState<number>(0);
  /** Dismissal state for the @ palette. */
  const [mentionDismissed, setMentionDismissed] = useState<boolean>(false);
  /* ── Message features ── */

  /** The message being replied to; renders as a quote strip above the composer. */
  const [replyTo, setReplyTo] = useState<ChatMsg | null>(null);

  /** The composer's in-flight typing ping timer (1.2s cadence while typing). */
  const typingPing = useRef<number | null>(null);

  /** The message open in the inline editor; only one at a time. */
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(
    null,
  );
  const [savingEdit, setSavingEdit] = useState(false);
  /** Per-message in-flight state, so one row's spinner cannot disable another's. */
  const [busyMsg, setBusyMsg] = useState<Record<string, boolean>>({});
  /** The message whose reaction picker is open. */
  const [reactingTo, setReactingTo] = useState<string | null>(null);
  const [forwarding, setForwarding] = useState<ChatMsg | null>(null);
  const [forwardRoom, setForwardRoom] = useState("");
  const [forwardingBusy, setForwardingBusy] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);
  /** The message staged for deletion; the ConfirmDialog owns the decision. */
  const [deletingMsg, setDeletingMsg] = useState<ChatMsg | null>(null);
  /** The group staged for a subgroup merge; the ConfirmDialog owns the decision. */
  const [mergingRoom, setMergingRoom] = useState<string | null>(null);
  const [newDm, setNewDm] = useState("");

  /** "Post as group decision" is in flight, so a double-click cannot double-post. */
  const [postingVerdict, setPostingVerdict] = useState(false);
  const [council, setCouncil] = useState<{
    topic: string;
    strategy: CouncilStrategy;
    busy: boolean;
    result: string | null;
  }>({ topic: "", strategy: "debate", busy: false, result: null });

  /**
   * The conversation scroller, for arrow-key roving focus.
   *
   * Every row is already a real `<button>`, so the list is one long tab stop
   * chain: reaching the transcript means tabbing past every conversation in the
   * sidebar first. The rows are located by DOM order at keypress time instead of
   * held in a ref array, so the keyboard path can never drift from the filter
   * that actually decided what is on screen.
   */
  const convListRef = useRef<HTMLDivElement>(null);

  /**
   * The composer's type list is surface-specific.
   *
   * Group rooms validate against the group intent vocabulary and direct
   * threads against the A2A mailbox vocabulary — the two overlap but are not
   * equal (`blocker` is a group-only intent, `incident` a DM-only kind).
   * Carrying a selection across the surfaces would render a `<select>` with
   * no matching option and be refused with a 422 on send, so an invalid
   * carry-over resolves to the surface's own default at render time.
   */
  const kindOptions = sel?.kind === "dm" ? DM_MESSAGE_KINDS : MESSAGE_KINDS;
  const effectiveKind = (kindOptions as readonly string[]).includes(kind)
    ? kind
    : sel?.kind === "dm"
      ? "message"
      : "discussion";

  /**
   * Answer a structured message card (task_request / handoff / review).
   *
   * The verdict is itself a structured message other agents consume: the same
   * thread, a verdict kind, and the card's id in `reply_to`, so a room's
   * decision history is a queryable message log rather than prose.
   */
  const answerCard = async (card: ChatMsg, verdict: "accept" | "decline" | "approve" | "reject") => {
    if (sel?.kind !== "group") return;
    const verdictKind =
      card.kind === "review"
        ? verdict === "approve"
          ? "review_approved"
          : "review_rejected"
        : verdict === "accept"
          ? "task_accepted"
          : "task_declined";
    const note =
      verdict === "accept" || verdict === "approve" ? "Approved by the operator." : "Declined by the operator.";
    try {
      await postToRoom(sel.name, OPERATOR, note, verdictKind, card.id);
      void openRoom(sel.name);
    } catch (e) {
      setError(errMsg(e));
    }
  };

  /** Ping typing while the operator composes in a group room (1.2s cadence). */
  const pingTyping = (text: string) => {
    if (sel?.kind !== "group") return;
    setDraft(text);
    if (!text.trim()) return;
    if (typingPing.current) window.clearTimeout(typingPing.current);
    typingPing.current = window.setTimeout(() => {
      void setRoomTyping(sel.name, OPERATOR, true).catch(() => undefined);
    }, 1200);
  };

  // The ping is ref-held like the room's typing auto-clear, so it is released
  // with the workspace: a pending frame must not fire after it is gone.
  useEffect(() => () => {
    if (typingPing.current) window.clearTimeout(typingPing.current);
  }, []);

  const markBusy = (id: string, on: boolean) =>
    setBusyMsg((prev) => {
      const next = { ...prev };
      if (on) next[id] = true;
      else delete next[id];
      return next;
    });

  // ── @ tag palette state (mirrors Composer's logic) ──

  /** Convert agents to rows (includes @role:, @everyone, @bot: qualifiers). */
  const rosterRows = useMemo(
    () =>
      buildMentionRows({
        agents: mentionAgents,
        activeHandle: null, // No "switch" mode in MessagesSection
        allowSwitch: false,
      }),
    [mentionAgents],
  );

  /** The @ token the caret is in, or null. */
  const mentionTrigger = useMemo(() => {
    if (mentionDismissed) return null;
    return findMentionAtCaret(draft, caret);
  }, [draft, caret, mentionDismissed]);

  const mentionFilter = useMemo(() => {
    if (!mentionTrigger) return null;
    return filterMentionRows(rosterRows, mentionTrigger);
  }, [rosterRows, mentionTrigger]);

  const mentionRows: MentionRow[] = useMemo(
    () => (mentionFilter ? mentionFilter.visible : []),
    [mentionFilter],
  );

  /** Rows grouped under their section heading, for the palette body. */
  const sections = useMemo(() => mentionSections(mentionRows), [mentionRows]);

  /**
   * The persistent strip under the input, and why it is not optional.
   *
   * A tag that addresses nobody is silent by construction: the server resolves
   * an unknown handle to nothing rather than to a near match, so the message
   * goes out and nobody is called. Previewing that before send is the only point
   * at which the operator can still fix it.
   */
  const tagStatus = useMemo(() => {
    if (countMentionTokens(draft) === 0) return null;
    return parseMentions(draft, rosterHandles(mentionAgents), departmentRoleIndex(mentionAgents));
  }, [draft, mentionAgents]);

  /**
   * Server-side mention preview for group rooms.
   *
   * In a group chat (`sel.kind === "group"`), the server owns the authoritative
   * resolution — it has the room's roster, the member departments for `@role:`,
   * and the fan-out ceiling. The client mirror is used only for DMs.
   */
  // The previous draft's resolution must never stand in for this one, and a
  // superseded read must never land. The hook owns both halves now: its
  // effect resets the read to loading on a `[sel, draft]` change — the same
  // effect point at which the hand-rolled version cleared both states,
  // before the new load settles — and its cleanup cancels the run it
  // replaces. An in-flight flag is deliberately NOT a dependency here,
  // exactly as before: a setState in its own dependency array re-ran the
  // effect, fired the cleanup, and discarded the response the run had just
  // requested, so the strip said "checking with the room…" forever and a
  // failure could never surface. While disabled (not a group room, or no
  // mention tokens) the hook retains its last settled read, so the
  // derivations below gate on `previewEnabled` to reproduce the old
  // tokenless clear: both names read null until the enabled load settles.
  const previewRoomName = sel?.kind === "group" ? sel.name : null;
  const previewEnabled = previewRoomName !== null && countMentionTokens(draft) > 0;
  const { read: serverPreview } = useAsyncRead<MentionPreviewResponse>({
    load: () => previewMentions(previewRoomName ?? "", draft, OPERATOR),
    deps: [sel, draft],
    enabled: previewEnabled,
  });
  const serverTagStatus =
    previewEnabled && serverPreview.state === "ok" ? serverPreview.value : null;
  const serverPreviewError =
    previewEnabled && serverPreview.state === "error" ? serverPreview.reason : null;

  /** The authoritative status: server in a room, client mirror in a DM. */
  const authoritativeStatus = sel?.kind === "group" ? serverTagStatus : tagStatus;

  /**
   * What the tag strip renders, and which authority it came from.
   *
   * For a room the server's preview is the authority. When that read fails the
   * strip falls back to the client mirror *and says so* — a tag the room would
   * have resolved (or the reverse) is the one lie this strip exists to
   * prevent.
   */
  const tagStrip = authoritativeStatus ?? (serverPreviewError ? tagStatus : null);
  const tagStripFromRoom = Boolean(authoritativeStatus) && sel?.kind === "group";
  const tagStripFromMirror =
    !authoritativeStatus && Boolean(serverPreviewError) && Boolean(tagStatus);

  /** The palette row the arrow keys act on, clamped to what it is showing. */
  const activeMention =
    mentionRows.length === 0
      ? -1
      : Math.min(mentionIndex, mentionRows.length - 1);

  /**
   * Apply one palette row: the token written is `row.token` verbatim.
   *
   * Every insertion is the canonical `@bot:` / `@role:` / `@everyone` spelling
   * the server resolves. The palette never writes the raw characters the
   * operator typed, because an abbreviated handle the server cannot match is
   * how a tag silently addresses nobody.
   */
  const chooseMention = (row: MentionRow) => {
    if (!mentionTrigger || row.refusal) return;
    const applied = applyMention(draft, mentionTrigger, row);
    setDraft(applied.text);
    setCaret(applied.caret);
    setMentionIndex(0);
  };

  /**
   * The composer's keys, with the palette owning the ones it is showing.
   *
   * While the palette is open, ↑/↓ walk it, Enter/Tab apply the highlighted
   * row and Escape dismisses it — each handled before Enter's send, so one
   * keypress can never both pick a tag and post a half-finished message.
   */
  const onComposerKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (mentionRows.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setMentionIndex((i) => (i + 1) % mentionRows.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex((i) => (i - 1 + mentionRows.length) % mentionRows.length);
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        const mention = mentionRows[activeMention];
        if (activeMention >= 0 && mention) chooseMention(mention);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setMentionDismissed(true);
        return;
      }
    }
    if (e.key === "Enter") void send();
  };

  /** Open (or reuse) a direct thread with a named agent. */
  const startDm = () => {
    const name = newDm.trim();
    if (!name || !props.threadId) return;
    ensureRosterAgent(props.threadId, name)
      .then(() => {
        setNewDm("");
        // Registering the agent is not opening the conversation: open the
        // direct thread with them, seeded with whatever history is already
        // loaded, so the control does what its label says.
        openDm(name, dms.find((d) => d.peer === name)?.messages ?? []);
        return load();
      })
      .catch((er) => setError(errMsg(er)));
  };

  const send = async () => {
    if (!draft.trim() || sending) return;
    if (sel?.kind === "group") {
      setSending(true);
      try {
        await postToRoom(
          sel.name,
          OPERATOR,
          draft.trim(),
          effectiveKind,
          replyTo?.id ?? null,
        );
        setDraft("");
        // A consumed reply is cleared in the same commit as the send it
        // belonged to: leaving it would silently re-attach the next message
        // to a reply that already went out.
        setReplyTo(null);
        await openRoom(sel.name);
      } catch (e) {
        setError(errMsg(e));
      } finally {
        setSending(false);
      }
    } else if (sel?.kind === "dm" && props.threadId) {
      setSending(true);
      try {
        await sendAgentMessage(
          props.threadId,
          OPERATOR,
          sel.peer,
          draft.trim(),
          effectiveKind,
        );
        setDraft("");
        await load(true);
      } catch (e) {
        setError(errMsg(e));
      } finally {
        setSending(false);
      }
    }
  };

  const onSaveEdit = async (messageId: string) => {
    if (!editing || savingEdit) return;
    const text = editing.text.trim();
    if (!text || sel?.kind !== "group") {
      setError("An edited message cannot be empty.");
      return;
    }
    setSavingEdit(true);
    markBusy(messageId, true);
    try {
      await editRoomMessage(sel.name, messageId, text);
      setEditing(null);
      await refreshRoom(sel.name);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setSavingEdit(false);
      markBusy(messageId, false);
    }
  };

  const onDeleteMessage = async (m: ChatMsg) => {
    if (sel?.kind !== "group" || busyMsg[m.id]) return;
    markBusy(m.id, true);
    try {
      await deleteRoomMessage(sel.name, m.id);
      if (editing?.id === m.id) setEditing(null);
      await refreshRoom(sel.name);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      markBusy(m.id, false);
    }
  };

  const onReact = async (m: ChatMsg, emoji: string) => {
    if (sel?.kind !== "group" || busyMsg[m.id]) return;
    markBusy(m.id, true);
    try {
      // The server's map is the result; the local row is never painted as
      // reacted before the gateway confirmed it.
      await reactToRoomMessage(sel.name, m.id, OPERATOR, emoji);
      setReactingTo((cur) => (cur === m.id ? null : cur));
      await openRoom(sel.name);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      markBusy(m.id, false);
    }
  };

  const onForward = async () => {
    if (sel?.kind !== "group" || !forwarding || forwardingBusy) return;
    const target = forwardRoom.trim();
    if (!target) return;
    setForwardingBusy(true);
    markBusy(forwarding.id, true);
    try {
      await forwardRoomMessage(sel.name, forwarding.id, target, OPERATOR);
      setForwarding(null);
      setForwardRoom("");
      await load();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setForwardingBusy(false);
      markBusy(forwarding.id, false);
    }
  };

  const onCopy = async (m: ChatMsg) => {
    try {
      await navigator.clipboard.writeText(m.content);
      setCopied(m.id);
      window.setTimeout(
        () => setCopied((cur) => (cur === m.id ? null : cur)),
        1500,
      );
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const onCouncil = async () => {
    if (council.topic.trim().length < 2 || council.busy) return;
    setCouncil((c) => ({ ...c, busy: true, result: null }));
    try {
      const verdict = await runCouncil(
        council.topic.trim(),
        council.strategy,
        3,
      );
      setCouncil((c) => ({ ...c, busy: false, result: verdict }));
    } catch (e) {
      setError(errMsg(e));
      setCouncil((c) => ({ ...c, busy: false }));
    }
  };

  const postVerdict = async () => {
    if (sel?.kind !== "group" || !council.result) return;
    if (postingVerdict) return;
    setPostingVerdict(true);
    try {
      await postToRoom(
        sel.name,
        OPERATOR,
        `Council verdict (${council.strategy}):\n${council.result.slice(0, 1500)}`,
        "decision",
      );
      setCouncil({ topic: "", strategy: "debate", busy: false, result: null });
      await openRoom(sel.name);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setPostingVerdict(false);
    }
  };

  // Delegates to lib/time.ts so this pane, the roster and the transcript all
  // read one clock vocabulary. `""` renders no time, never a fabricated one.
  const fmtTime = (at: string | null) => clockTime(at) ?? "";

  const dayLabel = useCallback((at: string | null) => sharedDayLabel(at) ?? "", []);


  /** The quoted row a reply points at, or null when it was deleted/unknown. */
  const quoted = (m: ChatMsg): ChatMsg | null => {
    if (!m.replyTo) return null;
    return activeMsgs.find((x) => x.id === m.replyTo) ?? null;
  };

  /**
   * Arrow-key roving focus across the conversation rows.
   *
   * Home/End jump to the ends and ↑/↓ step one row, which is the usual listbox
   * behaviour. It moves focus only — it never changes the selection — so the
   * row that opens is still chosen by an explicit Enter or click, and a reader
   * can walk the list to hear what is in the inbox without opening twelve rooms.
   * When nothing inside the list holds focus (the pointer is elsewhere, or the
   * scroller itself was focused) the first row is taken, so the key is useful
   * instead of dead.
   */
  const onConvKeyDown = (e: React.KeyboardEvent<HTMLElement>) => {
    // Alt+Arrow is the workspace's previous/next chord and Ctrl/Cmd+Arrow
    // belongs to the platform: only a bare arrow moves roving focus, or the
    // same keypress would both move focus and open a conversation.
    if (!isPlainArrow(e)) return;
    if (
      e.key !== "ArrowDown" &&
      e.key !== "ArrowUp" &&
      e.key !== "Home" &&
      e.key !== "End"
    )
      return;
    const rows = convListRef.current?.querySelectorAll<HTMLButtonElement>(
      "[data-conv-row]",
    );
    if (!rows || rows.length === 0) return;
    e.preventDefault();
    const here = Array.from(rows).indexOf(
      document.activeElement as HTMLButtonElement,
    );
    const target =
      here === -1
        ? e.key === "End"
          ? rows[rows.length - 1]
          : rows[0]
        : e.key === "ArrowDown"
          ? rows[Math.min(here + 1, rows.length - 1)]
          : e.key === "ArrowUp"
            ? rows[Math.max(here - 1, 0)]
            : e.key === "Home"
              ? rows[0]
              : rows[rows.length - 1];
    target?.focus();
  };

  return {
    rooms,
    setRooms,
    dms,
    setDms,
    roomMsgs,
    setRoomMsgs,
    roster,
    setRoster,
    events,
    setEvents,
    roomsError,
    setRoomsError,
    dmsError,
    setDmsError,
    rosterError,
    setRosterError,
    eventsError,
    setEventsError,
    loading,
    setLoading,
    roomRead,
    setRoomRead,
    roomReadError,
    setRoomReadError,
    groupCompanies,
    setGroupCompanies,
    groupCompaniesNote,
    setGroupCompaniesNote,
    groupProjects,
    setGroupProjects,
    groupProjectsNote,
    setGroupProjectsNote,
    tree,
    setTree,
    treeError,
    setTreeError,
    botAvatars,
    avatarByName,
    load,
    openRoom,
    openDm,
    openConversation,
    allConvs,
    botAvatarsRead,
    attentionByConv,
    matchesFilter,
    query,
    searchActive,
    searchHits,
    searchUnreadRooms,
    searchError,
    exitSearch,
    onSearchKeyDown,
    convs,
    scopedConvs,
    inboxBuckets,
    unreadByRoom,
    chipCounts,
    filterBarCounts,
    scopeCounts,
    inboxFilterCounts,
    inboxFilter,
    setInboxFilter,
    roomMsgList,
    activeMsgs,
    activeTitle,
    activeMembers,
    activeConvId,
    activeAttention,
    activeConv,
    activeProject,
    activeCompany,
    activePresence,
    activeMembersError,
    activeRoster,
    activeRosterError,
    activeBuckets,
    mentionAgents,
    totalUnread,
    refreshRoom,
    atBottomRef,
    bottomRef,
    lastMsgId,
    onTranscriptScroll,
    transcriptRef,
    draft,
    setDraft,
    setKind,
    sending,
    setSending,
    caret,
    setCaret,
    mentionIndex,
    setMentionIndex,
    mentionDismissed,
    setMentionDismissed,
    replyTo,
    setReplyTo,
    typingPing,
    editing,
    setEditing,
    savingEdit,
    setSavingEdit,
    busyMsg,
    setBusyMsg,
    reactingTo,
    setReactingTo,
    forwarding,
    setForwarding,
    forwardRoom,
    setForwardRoom,
    forwardingBusy,
    setForwardingBusy,
    copied,
    setCopied,
    deletingMsg,
    setDeletingMsg,
    mergingRoom,
    setMergingRoom,
    postingVerdict,
    setPostingVerdict,
    council,
    setCouncil,
    convListRef,
    answerCard,
    pingTyping,
    markBusy,
    rosterRows,
    mentionTrigger,
    mentionFilter,
    mentionRows,
    sections,
    tagStatus,
    previewRoomName,
    previewEnabled,
    serverTagStatus,
    serverPreviewError,
    authoritativeStatus,
    tagStrip,
    tagStripFromRoom,
    tagStripFromMirror,
    activeMention,
    chooseMention,
    onComposerKeyDown,
    startDm,
    send,
    onSaveEdit,
    onDeleteMessage,
    onReact,
    onForward,
    onCopy,
    onCouncil,
    postVerdict,
    fmtTime,
    dayLabel,
    quoted,
    onConvKeyDown,
    kind: effectiveKind,
    newDm,
    setNewDm,
    serverPreview,
  };
}
