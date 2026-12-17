"use client";

import React, { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  hydrateKanbanCards,
  loadCards,
  saveCard,
  deleteCard,
  emptyCard,
  mergeServerCards,
  pushStatus,
  boardStats,
  COLUMNS,
  Card,
  CardStatus,
  Priority,
} from "@/lib/kanban-board";
import {
  listPluginKanbanCards,
  getPluginKanbanCard,
  createPluginCard,
  updatePluginCard,
  deletePluginCard,
  movePluginKanbanCard,
  startCardWork,
  stopCardWork,
  logCardTime,
  setCardDependencies,
  setCardEstimate,
  getBoardWip,
  boardMetricsHistory,
  subscribeBoardEvents,
  listRecurringCards,
  createRecurringCard,
  deleteRecurringCard,
  instantiateRecurringCard,
  cardIdentity,
  dedupeCardsByIdentity,
  applyServerBlockedReasons,
  saveCardBlockedReason,
  saveCardSyncFields,
  describeBoardStream,
  type CardSyncFields,
  type KanbanMetricsSnapshot,
  type RecurringCardDef,
} from "@/lib/kanban";
import { kanbanCardsToCsv } from "@/lib/kanban-export";
import { EntityLink } from "@/components/common/EntityLink";
import { listCompanies, CompanySummary } from "@/lib/company";
import { listProjects } from "@/lib/projects";
import { uniqueFilterLabels } from "@/lib/kanban-filter-options";
import {
  companyForProject,
  projectsForCompany,
  projectFitsCompany,
} from "@/lib/kanban-scope";
import { botRosterLabel, collidingBotLabels } from "@/types/bots";
import {
  EmptyState,
  ErrorBox,
  Notice,
  Btn,
  Badge,
  Field,
  inputCls,
  Modal,
} from "@/components/ui";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  StateBoundary,
} from "@/components/patterns";
import { errMsg } from "@/lib/http";
import { isNoCompanyConfigured, serverReason } from "@/lib/server-reasons";
import {
  Plus,
  Search,
  RefreshCw,
  CalendarClock,
  User,
  Flag,
  X,
  ChevronLeft,
  ChevronRight,
  Trash2,
  ExternalLink,
  Clock,
  Timer,
  Layers,
  GitBranch,
  ListChecks,
  Play,
  Square,
  RadioTower,
} from "lucide-react";

export interface BoardBot {
  name: string;
  display_name: string;
  avatar?: string;
}

export interface BoardProject {
  id: string;
  name: string;
  /** Owning company from the project record; null means a standalone project. */
  companyId?: string | null;
}

const PRIORITY_TONE: Record<Priority, "gray" | "blue" | "amber" | undefined> = {
  low: "gray",
  medium: "blue",
  high: "amber",
  urgent: undefined,
};

export function KanbanSection(props: {
  bots: BoardBot[];
  /**
   * Open one project's full read (the Projects view's drill-down).
   *
   * Offered only while the board is filtered to a single project — a board
   * showing every project has no one project to open, and "All projects" plus
   * a link named after no project would be a control pointing nowhere.
   */
  onOpenProjectDetails?: (projectId: string) => void;
  /**
   * One-shot request from another surface (a project card, its hub, a company
   * row) to open the board ALREADY filtered to that project.
   *
   * The filter is local state, so a bare view switch would land on every
   * project at once and the operator would have to find the filter and re-pick.
   */
  openProjectRequest?: { projectId: string; nonce: number } | null;
  /** Acknowledge the request above, so it cannot re-fire on the next mount. */
  onOpenProjectRequestHandled?: () => void;
  /**
   * One-shot request from another surface (a bot profile's "open their board",
   * a board URL with `?assignee=`) to open the board ALREADY filtered to one
   * bot's cards.
   */
  openAssigneeRequest?: { bot: string; nonce: number } | null;
  /** Acknowledge the request above, so it cannot re-fire on the next mount. */
  onOpenAssigneeRequestHandled?: () => void;
}) {
  const [cards, setCards] = useState<Card[]>([]);
  const [projects, setProjects] = useState<BoardProject[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  // Separate load-failure flags: a failed projects fetch must not read as
  // "you have no projects", and a failed server-board fetch must not silently
  // degrade to local-only cards without saying so.
  const [projectsError, setProjectsError] = useState<string | null>(null);
  const [serverBoardError, setServerBoardError] = useState<string | null>(null);
  /**
   * The Gateway *answered* the board read with its documented
   * "no organization bootstrapped" 404.
   *
   * That is a configured-empty state, not a failed read, and folding it into
   * `serverBoardError` painted a healthy Gateway red with
   * "Server board unavailable — showing local cards only" on every default
   * install. The server's own sentence still travels; only the framing changes,
   * because the two states send an operator to different places (set up a
   * company vs. debug the Gateway).
   */
  const [serverBoardNotConfigured, setServerBoardNotConfigured] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [botFilter, setBotFilter] = useState("all");
  const [projectFilter, setProjectFilter] = useState("all");
  /** Company filter. `"all"` shows everything, `""` means "no company". */
  const [companyFilter, setCompanyFilter] = useState("all");
  const [boardScope, setBoardScope] = useState("default");
  /** Recurring-card definitions and the "new recurring card" form. */
  const [recurringOpen, setRecurringOpen] = useState(false);
  const [recurring, setRecurring] = useState<RecurringCardDef[]>([]);
  const [recurringDraft, setRecurringDraft] = useState({ title: "", everySeconds: 86400 });
  /** Bulk scope change fields (applied to the selected cards). */
  const [bulkCompany, setBulkCompany] = useState("__unchanged__");
  const [bulkProject, setBulkProject] = useState("__unchanged__");
  /** Column WIP limits for the active board, when the operator set any. */
  const [wip, setWip] = useState<Record<string, number>>({});
  /** Live-stream state: only "online" means the SSE channel is confirmed open. */
  const [streamStatus, setStreamStatus] = useState<"connecting" | "online" | "offline">("offline");
  /** When the current live-stream attempt began (null before the first one). */
  const [streamStartedAt, setStreamStartedAt] = useState<number | null>(null);
  /** Once-a-second clock so the pill can state how long it has been trying. */
  const [streamClock, setStreamClock] = useState(0);
  /** Bumped by the pill's Retry control to start a fresh subscription. */
  const [streamRetry, setStreamRetry] = useState(0);
  /** Previous stream status: a drop after "online" starts a new measurement. */
  const streamStatusRef = useRef<"connecting" | "online" | "offline">("offline");
  /** Swimlane grouping: none | assignee | project. */
  const [groupBy, setGroupBy] = useState<"none" | "assignee" | "project">("none");
  /** Bulk selection (stable card identities) for multi-move. */
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  /** Flow history for the active board (latest last). */
  const [flowHistory, setFlowHistory] = useState<KanbanMetricsSnapshot[]>([]);
  /** Boards overview: card counts per known scope. */
  const [boardCounts, setBoardCounts] = useState<Record<string, number>>({});
  /** Minutes typed into the editor's log-time box. */
  const [logMinutes, setLogMinutes] = useState("30");
  /** Comment draft appended to the card timeline on save. */
  const [commentDraft, setCommentDraft] = useState("");
  const [companies, setCompanies] = useState<CompanySummary[]>([]);
  const [priorityFilter, setPriorityFilter] = useState("all");
  const [editing, setEditing] = useState<Card | null>(null);
  // The refresh effects are installed once per board scope, so they would
  // otherwise test the `editing` value captured by that first render. Keep the
  // live flag in a ref, updated on every render, and test the ref instead.
  const editingRef = useRef(editing);
  editingRef.current = editing;
  const interactionRef = useRef(false);
  const [dragId, setDragId] = useState<string | null>(null);
  /** Card whose move is in flight. See `move()` for what this prevents. */
  const [busyCard, setBusyCard] = useState<string | null>(null);
  /** Heading ids for the two titled regions below the header (unique per mount). */
  const filtersHeadingId = useId();
  const cardsHeadingId = useId();

  /**
   * The newest load owns the board.
   *
   * Three triggers overlap - the 12s poll, live board events and a workspace
   * refresh - and each read is several awaits long. Without a generation the
   * slower, older read lands last and overwrites the newer cards with what the
   * board looked like before the last move. Every state write below is gated
   * on its generation still being current, so only the newest load applies.
   */
  const loadGeneration = useRef(0);

  const load = async (scopeOverride?: string, opts?: { refresh?: boolean }) => {
    const generation = loadGeneration.current + 1;
    loadGeneration.current = generation;
    const isCurrent = () => loadGeneration.current === generation;
    const activeScope = scopeOverride ?? boardScope;
    // Background refresh must not unmount the board into a skeleton (that
    // cancels an in-flight drag/move) - update cards in place instead.
    if (!opts?.refresh) {
      setLoading(true);
      // A foreground load is an explicit retry: it may clear the banners whose
      // reads it is about to repeat. A background refresh may not - it would
      // erase an unresolved failure before re-reading anything, leaving the
      // operator with no banner and no new evidence.
      setError(null);
      setProjectsError(null);
      setServerBoardError(null);
      setServerBoardNotConfigured(null);
    }
    try {
      // One row per durable card even before the server half is merged: the
      // stored board can carry two mirrors of the same card. A failed
      // preference read is reported here - the board keeps whatever it had,
      // but "nothing could be read" must not render as "you have no cards".
      const local = dedupeCardsByIdentity(
        await hydrateKanbanCards((reason) => {
          if (isCurrent()) {
            setError(`Your saved board could not be read: ${reason}`);
          }
        }),
      );
      listProjects()
        .then((p) => {
          if (!isCurrent()) return;
          // Keep only what the board needs, but carry the company link so
          // the scope dropdowns can enforce "project implies company".
          setProjects(
            p.map((project) => ({
              id: project.id,
              name: project.name,
              companyId: project.company_id ?? null,
            })),
          );
          setProjectsError(null);
        })
        .catch((e) => {
          if (!isCurrent()) return;
          // Keep whatever we had, but flag the failure — an empty <select>
          // plus this banner is "unavailable", not "no projects exist".
          setProjectsError(errMsg(e));
        });
      listCompanies()
        .then((c) => {
          if (isCurrent()) setCompanies(c);
        })
        .catch(() => {
          /* optional company list for board scope picker */
        });
      try {
        const server = await listPluginKanbanCards(activeScope);
        if (!isCurrent()) return;
        // One source of truth per card: a stored mirror and its plugin row can
        // name the same durable card with different ids, and duplicate keys
        // would also make React remount rows on every live sync. Distinct
        // cards from either half are all kept. The server's stored blocked
        // reason is carried back onto the row: it is a real card field the
        // merge does not model, and a fresh client must not show a blocked
        // card with no reason.
        setCards(
          applyServerBlockedReasons(
            dedupeCardsByIdentity(mergeServerCards(local, server)),
            server,
          ),
        );
        // This read answered, so a banner from an older board read is now
        // resolved - cleared here, not up front, so a refresh that fails keeps
        // the old reason until it has a new one.
        setServerBoardError(null);
        setServerBoardNotConfigured(null);
        // WIP limits and flow history ride the same scope; their absence is
        // an empty board annotation, not an error banner.
        getBoardWip(activeScope)
          .then((limits) => {
            if (isCurrent()) setWip(limits);
          })
          .catch(() => {
            if (isCurrent()) setWip({});
          });
        boardMetricsHistory(activeScope, 200)
          .then((history) => {
            if (isCurrent()) setFlowHistory(history);
          })
          .catch(() => {
            if (isCurrent()) setFlowHistory([]);
          });
      } catch (e) {
        if (!isCurrent()) return;
        setCards(local);
        // Keep the API client's status and Gateway detail visible. `errMsg`
        // intentionally turns some common HTTP statuses into generic copy,
        // which would hide actionable setup failures such as a missing active
        // organization behind a vague "board unavailable" banner.
        const message = serverReason(e);
        // …and the missing-organization 404 is not a banner of any kind: the
        // route answered. `backend/app/gateway/routers/company.py` raises it
        // whenever this owner has no company, which is the normal state of a
        // fresh install, so it gets the "not configured" state instead of the
        // load-failure one.
        if (isNoCompanyConfigured(e)) {
          setServerBoardNotConfigured(message);
        } else {
          setServerBoardError(message);
        }
      }
    } catch (e) {
      if (isCurrent()) setError(errMsg(e));
    } finally {
      // The newest read ends the loading state whatever kind it was: a
      // background refresh that superseded a slow first read must not leave
      // the skeleton up forever.
      if (isCurrent()) setLoading(false);
    }
  };

  useEffect(() => {
    load(boardScope);
    const onRefresh = () => {
      if (!editingRef.current && !interactionRef.current) void load(boardScope, { refresh: true });
    };
    window.addEventListener("phoenix:workspace-refresh", onRefresh);
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible" && !editingRef.current && !interactionRef.current) {
        void load(boardScope, { refresh: true });
      }
    }, 12000);
    return () => {
      window.removeEventListener("phoenix:workspace-refresh", onRefresh);
      window.clearInterval(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [boardScope]);

  // Live board events: a move, edit, or time entry anywhere on this board
  // re-reads immediately (throttled), so two viewers never disagree for more
  // than a moment. The 12s poll above stays as the safety net.
  useEffect(() => {
    let lastReload = 0;
    let pending = false;
    const reloadSoon = () => {
      if (pending) return;
      pending = true;
      const wait = Math.max(0, 1500 - (Date.now() - lastReload));
      window.setTimeout(() => {
        pending = false;
        lastReload = Date.now();
        if (document.visibilityState === "visible" && !editingRef.current && !interactionRef.current) {
          void load(boardScope, { refresh: true });
        }
      }, wait);
    };
    // Measure this attempt from its start: the pill counts from here until
    // the channel opens, and the Retry control (a dep) starts a fresh one.
    setStreamStartedAt(Date.now());
    setStreamClock(Date.now());
    streamStatusRef.current = "offline";
    const close = subscribeBoardEvents(boardScope, reloadSoon, (status) => {
      // A confirmed stream that drops starts a new attempt; the first
      // connect must keep counting across the helper's own retry backoff.
      if (status === "connecting" && streamStatusRef.current === "online") {
        setStreamStartedAt(Date.now());
        setStreamClock(Date.now());
      }
      streamStatusRef.current = status;
      setStreamStatus(status);
    }, reloadSoon);
    return () => {
      close();
      streamStatusRef.current = "offline";
      setStreamStatus("offline");
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [boardScope, streamRetry]);

  // Keep the handshake measurement moving while the stream is not open. The
  // board itself never waits on this: it renders and polls regardless.
  useEffect(() => {
    if (streamStatus === "online" || streamStartedAt === null) return;
    const timer = window.setInterval(() => setStreamClock(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [streamStatus, streamStartedAt]);

  /**
   * Apply a board request from another surface, then acknowledge it.
   *
   * The acknowledgement is the same one-shot discipline the project drill-down
   * uses: a request left standing re-fires on every later mount, so coming
   * back to the Board tab would silently snap the filter to a project the
   * operator had already navigated away from.
   */
  useEffect(() => {
    const request = props.openProjectRequest;
    if (!request) return;
    setProjectFilter(request.projectId);
    props.onOpenProjectRequestHandled?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.openProjectRequest]);

  useEffect(() => {
    const request = props.openAssigneeRequest;
    if (!request) return;
    setBotFilter(request.bot);
    props.onOpenAssigneeRequestHandled?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.openAssigneeRequest]);

  const botName = (name: string | null) =>
    !name
      ? "Unassigned"
      : props.bots.find((b) => b.name === name)?.display_name || name;
  const projectName = (c: Card) =>
    c.projectName ||
    projects.find((p) => p.id === c.projectId)?.name ||
    (c.projectId ? "Project" : "No project");
  /** Stored company wins; older board-derived mirrors are the fallback. */
  const cardCompany = (c: Card) => c.companyId ?? c.serverCompanyId ?? null;
  const companyName = (id: string | null | undefined) =>
    id
      ? companies.find((company) => company.company_id === id)?.name || `company ${id}`
      : "No company";

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return cards.filter((c) => {
      if (botFilter !== "all" && (c.agent || "") !== botFilter) return false;
      if (projectFilter !== "all" && (c.projectId || "") !== projectFilter)
        return false;
      if (companyFilter !== "all" && (cardCompany(c) || "") !== companyFilter)
        return false;
      if (priorityFilter !== "all" && c.priority !== priorityFilter)
        return false;
      if (
        q &&
        !`${c.title} ${c.description} ${c.evidence}`.toLowerCase().includes(q)
      )
        return false;
      return true;
    });
  }, [cards, search, botFilter, projectFilter, companyFilter, priorityFilter, companies]);

  const stats = useMemo(() => boardStats(filtered), [filtered]);

  const fmtDuration = (seconds: number) => {
    if (seconds <= 0) return "0m";
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor((seconds % 3600) / 60);
    return hours > 0 ? `${hours}h ${minutes}m` : `${minutes}m`;
  };

  /** Cards older than a week without movement age on the board. */
  const isStale = (c: Card) => {
    const updated = Date.parse(c.updatedAt);
    return Number.isFinite(updated) && Date.now() - updated > 7 * 24 * 3600 * 1000;
  };

  /** The swimlane a card belongs to, or null when lanes are off. */
  const laneKeyOf = (c: Card): string | null => {
    if (groupBy === "assignee") return c.agent || "unassigned";
    if (groupBy === "project")
      return c.projectName || (c.projectId ? `project ${c.projectId}` : "no project");
    return null;
  };

  /** The lane header label for a card. */
  const laneLabel = (c: Card): string => {
    const key = laneKeyOf(c);
    if (key === null) return "";
    return groupBy === "assignee" ? `👤 ${botName(key)}` : `📁 ${key}`;
  };
  const botLabelCollisions = useMemo(() => collidingBotLabels(props.bots), [props.bots]);
  const projectFilterLabels = useMemo(
    () => uniqueFilterLabels(projects.map((project) => ({ id: project.id, name: project.name }))),
    [projects],
  );

  /**
   * Swimlanes: within every column, cards group under a lane header so a
   * board carrying several projects or agents stays readable. `none` is the
   * flat board.
   */
  const lanes = useMemo(() => {
    if (groupBy === "none") return null;
    const map = new Map<string, Card[]>();
    for (const c of filtered) {
      const key =
        groupBy === "assignee"
          ? c.agent || "unassigned"
          : c.projectName || (c.projectId ? `project ${c.projectId}` : "no project");
      const bucket = map.get(key) ?? [];
      bucket.push(c);
      map.set(key, bucket);
    }
    return [...map.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  }, [filtered, groupBy]);

  /** Every board this operator can reach, with its live card count. */
  const boardChips = useMemo(() => {
    const chips = [{ id: "default", label: "Default" }];
    for (const p of projects) {
      chips.push({ id: `project:${p.id}`, label: projectFilterLabels.get(p.id) ?? p.name });
    }
    for (const c of companies) {
      chips.push({ id: `company:${c.company_id}`, label: c.name || c.company_id });
    }
    return chips;
  }, [projects, companies, projectFilterLabels]);

  /** The active board's label, for the board region's accessible name. */
  const activeBoardLabel =
    boardChips.find((chip) => chip.id === boardScope)?.label ?? "Default";

  // Boards overview: one cheap read per known scope so the strip shows real
  // counts. Failures leave the chip countless rather than lying with a zero.
  useEffect(() => {
    const scopes = boardChips.map((chip) => chip.id).filter((id) => id !== boardScope);
    let cancelled = false;
    void (async () => {
      const counts: Record<string, number> = {};
      await Promise.allSettled(
        scopes.map(async (scope) => {
          try {
            const rows = await listPluginKanbanCards(scope);
            if (!cancelled) counts[scope] = rows.length;
          } catch {
            // countless, not zero
          }
        }),
      );
      if (!cancelled) setBoardCounts((prev) => ({ ...prev, ...counts }));
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [boardChips.length, boardScope]);

  /**
   * Write one local card and apply it to the board in place.
   *
   * `saveCard` returns the locally persisted list, and using that as the next
   * board state dropped every server card that had no local mirror until the
   * next poll re-added it - the whole list churned on every move. The local
   * write still goes to the store; the board keeps its other rows.
   *
   * The preference write is asynchronous, so a failure is reported back here:
   * the store has already rolled the write back, and the optimistic row is
   * replaced by what the store actually holds (or dropped when it was a card
   * that never persisted). The old code swallowed the rejection and the card
   * stayed on screen as if it had been saved.
   */
  const applyLocalCard = (card: Card, note?: string) => {
    saveCard(card, note, (reason) => {
      setError(`Card change was not saved and has been undone: ${reason}`);
      const stored = loadCards();
      setCards((current) =>
        current.flatMap((row) => {
          if (cardIdentity(row) !== cardIdentity(card)) return [row];
          const restored = stored.find((s) => cardIdentity(s) === cardIdentity(card));
          return restored ? [restored] : [];
        }),
      );
    });
    setCards((current) => {
      const identity = cardIdentity(card);
      const at = current.findIndex((c) => cardIdentity(c) === identity);
      if (at < 0) return [card, ...current];
      return current.map((c, index) => (index === at ? card : c));
    });
  };

  /** Keep a moved card's compare-and-set version current after the server move. */
  const applyServerVersion = (card: Card, version: string) => {
    setCards((current) =>
      current.map((c) =>
        cardIdentity(c) === cardIdentity(card) ? { ...c, serverVersion: version } : c,
      ),
    );
  };

  /**
   * Move a server-backed card's stage through the owner of its board.
   *
   * A company-work mirror is moved on the company aggregate, which is keyed by
   * company and durable task id; the Kanban plugin board is moved on its own
   * card route with the board and version the row was read with. Sending a
   * company mirror to the plugin route used its `<company>::<task>` spelling as
   * a plugin card id the plugin does not have, so the move failed and the stage
   * snapped back.
   */
  const moveOnServer = async (
    card: Card,
    to: CardStatus,
    note: string,
    expectedVersion?: string | null,
  ): Promise<string | null> => {
    if (!card.serverId) return null;
    if (card.serverCompanyId) {
      await pushStatus(card, to);
      return null;
    }
    return movePluginKanbanCard(
      card.serverId,
      to,
      note,
      card.serverBoardId ?? boardScope,
      // A field patch just wrote the row, so the version read before it can be
      // stale; the caller passes the row's current one when it has it.
      expectedVersion ?? card.serverVersion ?? null,
    );
  };

  /**
   * Store a blocked reason on the server row after its stage write.
   *
   * The plugin's update and move routes have no blocked-reason field, so it
   * goes through the card sync route. A failure is returned (and shown),
   * never thrown into a caller's move handling: the stage did persist, and
   * reverting it would be a lie about what the server holds.
   */
  const persistBlockedReason = async (
    serverId: string,
    boardId: string,
    reason: string,
  ): Promise<string | null> => {
    const text = reason.trim();
    if (!text) return null;
    try {
      await saveCardBlockedReason(serverId, boardId, text);
      return null;
    } catch (e) {
      const message = `Stage saved, but the blocked reason could not be stored on the server: ${errMsg(e)}`;
      setError(message);
      return message;
    }
  };

  /**
   * One card move, locked for the round trip.
   *
   * `move` was unguarded and async, so two presses inside the request window
   * interleaved. `saveCard` is a read-modify-write of the whole board keyed on
   * the `card` captured at click time, so the second press wrote its snapshot
   * over the first press's result — and a server rejection on the first press
   * then rolled the card back to a `prev` that the second press had already
   * superseded. Net effect on a server-synced card: two clicks, two audit-log
   * writes, and a local stage that could be either move rather than the last
   * one. `busyCard` makes the second press a no-op instead.
   *
   * The revert is also conditional now: it only fires if the card is still at
   * the stage this call moved it to, so a later successful move is never undone
   * by an earlier failure.
   *
   * `onFailure` is how a batched caller learns a move did not complete: the
   * promise resolves either way (a bulk loop must keep going), and every
   * failure this function paints in the banner is also handed to the callback,
   * so the batch's own summary cannot clear the error it raised.
   */
  const move = async (
    card: Card,
    to: CardStatus,
    onFailure?: (reason: string) => void,
  ): Promise<void> => {
    if (card.status === to) return;
    if (busyCard) return;
    if (to === "blocked" && !card.blockedReason.trim()) {
      // The editor is where the reason is collected. Open it on the stage the
      // operator asked for, not the one the card is leaving: the reason field
      // only renders for a blocked card, so the old snapshot made the click a
      // dead end (and the next save put the stage straight back).
      setEditing({ ...card, status: to });
      setError("A blocked card needs a reason — added it in the editor.");
      // The bulk summary must not clear the banner the line above just set.
      onFailure?.("A blocked card needs a reason — added it in the editor.");
      return;
    }
    const prev = card.status;
    const next = { ...card, status: to };
    interactionRef.current = true;
    setBusyCard(cardIdentity(card));
    applyLocalCard(next, `${labelOf(prev)} → ${labelOf(to)}`);
    if (next.serverId) {
      try {
        const version = await moveOnServer(
          next,
          to,
          `${labelOf(prev)} → ${labelOf(to)}`,
        );
        if (version) applyServerVersion(card, version);
        // A drag/arrow to Blocked must not leave the reason in the mirror
        // alone: the move route cannot carry it, so it is written after.
        if (to === "blocked" && !next.serverCompanyId) {
          const reasonFailure = await persistBlockedReason(
            next.serverId,
            next.serverBoardId ?? boardScope,
            next.blockedReason,
          );
          if (reasonFailure) onFailure?.(reasonFailure);
        }
      } catch (e) {
        // Only undo our own move: a newer move must not be clobbered.
        const current = loadCards().find((c) => c.id === card.id);
        if (current && current.status === to) {
          applyLocalCard(
            { ...current, status: prev },
            `Server rejected move, reverted to ${labelOf(prev)}`,
          );
        }
        const reason = `Server board rejected "${to}": ${errMsg(e)}`;
        setError(reason);
        onFailure?.(reason);
      }
    }
    setBusyCard(null);
    interactionRef.current = false;
  };

  const loadRecurring = async () => {
    try {
      setRecurring(await listRecurringCards(boardScope));
    } catch (e) {
      setError(`Could not load recurring cards: ${errMsg(e)}`);
    }
  };

  const applyBulkScope = async () => {
    const targets = cards.filter(
      (c) => selectedIds.includes(cardIdentity(c)) && c.serverId,
    );
    if (!targets.length) {
      setError("Select at least one server card first.");
      return;
    }
    const project =
      bulkProject === "__unchanged__"
        ? undefined
        : bulkProject === ""
          ? null
          : bulkProject;
    const company =
      bulkCompany === "__unchanged__"
        ? undefined
        : bulkCompany === ""
          ? null
          : bulkCompany;
    const failed: string[] = [];
    for (const card of targets) {
      try {
        const patch: { project_id?: string | null; project_name?: string | null; company_id?: string | null } = {};
        if (project !== undefined) {
          patch.project_id = project;
          patch.project_name = project
            ? (projects.find((p) => p.id === project)?.name ?? "")
            : null;
        }
        if (company !== undefined) patch.company_id = company;
        await updatePluginCard(card.serverId as string, patch);
      } catch (e) {
        failed.push(`${card.title || card.id}: ${errMsg(e)}`);
      }
    }
    setSelectedIds([]);
    setBulkCompany("__unchanged__");
    setBulkProject("__unchanged__");
    setError(
      failed.length
        ? `Updated ${targets.length - failed.length} card(s); ${failed.length} failed — ${failed.slice(0, 3).join("; ")}`
        : null,
    );
    await load(boardScope, { refresh: true });
  };

  const duplicateCard = async (card: Card) => {
    try {
      await createPluginCard(boardScope, {
        title: `${card.title} (copy)`,
        description: card.description,
        status: card.status,
        assignee: card.agent,
        priority: card.priority,
        project_id: card.projectId,
        project_name: card.projectName || null,
        company_id: cardCompany(card),
      });
      setEditing(null);
      await load(boardScope, { refresh: true });
    } catch (e) {
      setError(`Could not duplicate card: ${errMsg(e)}`);
    }
  };

  const exportCsv = () => {
    const csv = kanbanCardsToCsv(
      cards.map((c) => ({
        id: c.serverId ?? c.id,
        title: c.title,
        status: c.status,
        priority: c.priority,
        assignee: c.agent,
        companyId: cardCompany(c),
        projectId: c.projectId,
        projectName: c.projectName,
        estimateHours: c.estimateHours,
        timeSpentSeconds: c.timeSpentSeconds,
        dependencies: c.dependencies,
      })),
    );
    const blob = new Blob([csv], { type: "text/csv;charset=utf-8;" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = `kanban-${boardScope.replace(/[^a-z0-9_-]/gi, "_")}-${new Date().toISOString().slice(0, 10)}.csv`;
    link.click();
    // Revoke after the browser has had a chance to open the download.
    window.setTimeout(() => URL.revokeObjectURL(url), 5000);
  };

  const saveEditing = async (card: Card) => {
    const title = card.title.trim();
    if (!title) {
      setError("A task needs a title before it can be saved.");
      return;
    }
    if (card.status === "blocked" && !card.blockedReason.trim()) {
      setError("A blocked task needs a reason.");
      return;
    }
    // Identity, not the raw id: a live re-read may have re-keyed the row while
    // the editor held a snapshot, and an id miss would create a second card.
    const existing = cards.find((item) => cardIdentity(item) === cardIdentity(card));
    let next = { ...card, title };
    /**
     * The row's version after the field patch below, when one ran.
     *
     * The patch is a write of its own, so the version the board read earlier
     * can already be stale by the time the stage move runs; the move then
     * loses the compare-and-set and the operator's edit is refused. The patch
     * answer is the row's current version and is what the move must send.
     */
    let patchedVersion: string | null = null;
    if (!existing) {
      try {
        const created = await createPluginCard(boardScope, {
          title,
          description: next.description,
          status: next.status,
          assignee: next.agent,
          priority: next.priority,
          project_id: next.projectId,
          project_name: next.projectName || null,
          company_id: cardCompany(next),
        });
        next = { ...next, id: `srv-${created.id}`, serverId: created.id };
      } catch (e) {
        setError(`Could not save card to server: ${errMsg(e)}`);
        return;
      }
    } else if (existing.serverId) {
      try {
        const patched = await updatePluginCard(existing.serverId, {
          title,
          description: next.description,
          assignee: next.agent,
          priority: next.priority,
          estimate_hours: next.estimateHours,
          // The field edits the update route accepts. A deadline or evidence
          // the operator emptied is cleared by the sync write below: this
          // route has no null-clear for its string fields.
          ...(next.deadline ? { deadline: next.deadline } : {}),
          ...(next.evidence ? { evidence: next.evidence } : {}),
          progress: next.progress,
          project_id: next.projectId,
          project_name: next.projectName || null,
          company_id: cardCompany(next),
          ...(commentDraft.trim() ? { comment: commentDraft.trim() } : {}),
        });
        patchedVersion = patched.version ?? null;
        // Our own write moved the row on: keep the board's version current so
        // a retry after a later failure does not resend the stale one.
        if (patchedVersion) applyServerVersion(existing, patchedVersion);
      } catch (e) {
        setError(`Could not update card on server: ${errMsg(e)}`);
        return;
      }
    }
    applyLocalCard(next, existing ? "Task details updated." : "Task created.");
    setCommentDraft("");
    setError(null);

    if (existing?.serverId && existing.status !== next.status) {
      // The field patch above wrote the row, so the version read before it is
      // known stale. If its answer carried no version, re-read the row instead
      // of sending the pre-patch one into a guaranteed 409; when no current
      // version can be confirmed, refuse the move and say so rather than move
      // on a version we know is stale.
      let moveVersion = patchedVersion;
      const refuseMove = (detail: string) => {
        const restored = { ...next, status: existing.status };
        applyLocalCard(restored, "Stage not changed.");
        setEditing(restored);
        setError(
          `The card details were saved, but its stage was not changed: ${detail} Reload the board and retry.`,
        );
      };
      if (!moveVersion && !existing.serverCompanyId) {
        try {
          moveVersion = (await getPluginKanbanCard(existing.serverId)).version ?? null;
        } catch (e) {
          refuseMove(`the current version could not be re-read (${errMsg(e)}).`);
          return;
        }
        if (!moveVersion) {
          refuseMove("the server did not report the card's current version.");
          return;
        }
      }
      try {
        const version = await moveOnServer(
          existing,
          next.status,
          `${labelOf(existing.status)} → ${labelOf(next.status)}`,
          moveVersion,
        );
        if (version) applyServerVersion(existing, version);
      } catch (e) {
        const restored = { ...next, status: existing.status };
        applyLocalCard(restored, "Server rejected stage change; prior stage restored.");
        setEditing(restored);
        setError(errMsg(e));
        return;
      }
    }

    // Writes the update and move routes cannot carry. Dependencies have their
    // own route; tests, files, acceptance, the blocked reason, and an emptied
    // deadline/evidence are stored by the full-card sync. All of them run after
    // the stage move so the synced card carries the final stage.
    const serverId = existing?.serverId ?? next.serverId;
    if (serverId && !existing?.serverCompanyId) {
      const serverBoardId = existing?.serverBoardId ?? boardScope;
      const failures: string[] = [];
      const dependenciesChanged = existing
        ? existing.dependencies.length !== next.dependencies.length ||
          existing.dependencies.some((dep, index) => dep !== next.dependencies[index])
        : next.dependencies.length > 0;
      if (dependenciesChanged) {
        try {
          await setCardDependencies(serverId, next.dependencies, serverBoardId);
        } catch (e) {
          failures.push(`dependencies: ${errMsg(e)}`);
        }
      }
      const syncFields: CardSyncFields = {
        tests: next.tests || null,
        files: next.files,
        acceptance: next.acceptance || null,
      };
      if (!next.deadline) syncFields.deadline = null;
      if (!next.evidence) syncFields.evidence = null;
      if (next.status === "blocked") syncFields.blocked_reason = next.blockedReason.trim();
      try {
        await saveCardSyncFields(serverId, serverBoardId, syncFields);
      } catch (e) {
        failures.push(`card fields: ${errMsg(e)}`);
      }
      if (failures.length) {
        setError(`Card saved, but not every detail reached the server: ${failures.join("; ")}`);
        setEditing(null);
        return;
      }
    }
    setEditing(null);
  };

  const removeEditing = async (card: Card) => {
    if (card.serverId) {
      try {
        await deletePluginCard(card.serverId);
      } catch (e) {
        setError(`Could not delete card on server: ${errMsg(e)}`);
        return;
      }
    }
    // A failed preference write is reported and the row is put back: the store
    // rolled the delete back, so the board must not keep showing it gone.
    deleteCard(card.id, (reason) => {
      setError(`Card was removed from the server but the local board could not be saved: ${reason}`);
      setCards((current) =>
        current.some((c) => cardIdentity(c) === cardIdentity(card)) ? current : [card, ...current],
      );
    });
    // Drop the one card, not the board: `deleteCard` returns only the locally
    // persisted rows, which would also unmount every server card.
    setCards((current) =>
      current.filter((c) => cardIdentity(c) !== cardIdentity(card)),
    );
    setEditing(null);
  };

  /** Start the card's work timer (operator holds it). */
  const startWork = async (card: Card) => {
    try {
      const data = await startCardWork(card.serverId ?? card.id, "human", boardScope);
      setEditing((prev) =>
        prev && prev.id === card.id
          ? {
              ...prev,
              timeSpentSeconds: Number(data.time_spent_seconds ?? 0),
              openSessionFor: "human",
            }
          : prev,
      );
      void load(boardScope, { refresh: true });
    } catch (e) {
      setError(`Could not start the timer: ${errMsg(e)}`);
    }
  };

  /** Stop the card's running timer and bank the measured time. */
  const stopWork = async (card: Card) => {
    try {
      const data = await stopCardWork(card.serverId ?? card.id, boardScope);
      setEditing((prev) =>
        prev && prev.id === card.id
          ? {
              ...prev,
              timeSpentSeconds: Number(data.time_spent_seconds ?? 0),
              openSessionFor: null,
            }
          : prev,
      );
      void load(boardScope, { refresh: true });
    } catch (e) {
      setError(`Could not stop the timer: ${errMsg(e)}`);
    }
  };

  /** Bank minutes typed in the editor's log box. */
  const logTime = async (card: Card) => {
    const minutes = Number(logMinutes);
    if (!Number.isFinite(minutes) || minutes <= 0) {
      setError("Log time needs a positive number of minutes.");
      return;
    }
    try {
      const data = await logCardTime(
        card.serverId ?? card.id,
        Math.round(minutes * 60),
        "human",
        undefined,
        boardScope,
      );
      setEditing((prev) =>
        prev && prev.id === card.id
          ? { ...prev, timeSpentSeconds: Number(data.time_spent_seconds ?? 0) }
          : prev,
      );
      setLogMinutes("30");
      void load(boardScope, { refresh: true });
    } catch (e) {
      setError(`Could not log time: ${errMsg(e)}`);
    }
  };

  const labelOf = (s: CardStatus) =>
    COLUMNS.find((c) => c.id === s)?.label || s;

  const overdue = (c: Card) =>
    c.status !== "done" && c.deadline
      ? new Date(c.deadline).getTime() < Date.now()
      : false;

  /**
   * The live-stream handshake as measured, not assumed: what it is connecting
   * to and how long this attempt has run. Past the documented window the pill
   * says the stream is not connected (and offers a retry) instead of claiming
   * "Connecting" forever. The board content never waits on this.
   */
  const streamElapsedMs =
    streamStartedAt === null ? null : Math.max(0, streamClock - streamStartedAt);
  const streamReadout = describeBoardStream(
    streamStatus,
    streamElapsedMs,
    `the ${activeBoardLabel} board's live stream`,
  );

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Board"
          description="Every piece of work as a card: pick it up, move it across, attach evidence. Server board cards sync automatically."
          badge={
            <span
              className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs ${
                streamStatus === "online"
                  ? "border-agent-status-online/40 text-agent-status-online"
                  : streamReadout.overdue
                    ? "border-agent-status-attention/40 text-agent-status-attention"
                    : "border-agent-line-subtle text-agent-ink-secondary"
              }`}
              title={streamReadout.detail}
              data-stream-status={streamStatus}
            >
              <RadioTower className="size-3" aria-hidden="true" />
              {/*
                Not a live region: the elapsed counter changes every second,
                and announcing each tick would interrupt a screen reader.
                The pill is readable on demand; the title carries the detail.
              */}
              <span>{streamReadout.label}</span>
              {streamReadout.retry && (
                <button
                  type="button"
                  onClick={() => setStreamRetry((attempt) => attempt + 1)}
                  className="ml-1 rounded px-1 py-0.5 text-xs font-semibold underline underline-offset-2 hover:bg-agent-surface-raised cursor-pointer"
                  aria-label="Retry the live board stream"
                >
                  Retry
                </button>
              )}
            </span>
          }
          actions={
            <>
              <div className="flex gap-2 text-xs">
                <Badge tone="blue">{stats.total} cards</Badge>
                <Badge tone="green">{stats.done} done</Badge>
                {stats.blocked > 0 && (
                  <Badge tone="amber">{stats.blocked} blocked</Badge>
                )}
              </div>
              <Btn variant="ghost" onClick={() => void load()}>
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
              <Btn
                variant="ghost"
                onClick={() => {
                  setRecurringOpen(true);
                  void loadRecurring();
                }}
              >
                <Layers className="size-3.5" /> Recurring
              </Btn>
              <Btn variant="ghost" onClick={exportCsv}>
                <ListChecks className="size-3.5" /> Export CSV
              </Btn>
              <Btn onClick={() => setEditing(emptyCard())}>
                <Plus className="size-3.5" /> New task
              </Btn>
            </>
          }
        />

        {error && <ErrorBox message={error} onRetry={() => void load()} />}
        {projectsError && (
          <ErrorBox
            message={`Project list unavailable — project filter options below may be incomplete; this is a load failure, not an empty project list. (${projectsError})`}
            onRetry={() => void load()}
          />
        )}
        {serverBoardError && (
          <ErrorBox
            message={`Server board unavailable — showing local cards only. Server-synced tasks may be missing. ${serverBoardError}`}
            onRetry={() => void load()}
          />
        )}
        {serverBoardNotConfigured && (
          <Notice
            message={`Server board not configured — ${serverBoardNotConfigured} Cards you create here stay in this browser until an organization exists.`}
          />
        )}

        <SettingsCard
          title="Boards"
          description="Every board this operator can reach. Counts are read live; a missing count means that board did not answer."
        >
          <div className="py-3">
            <PageTabs
              aria-label="Boards"
              variant="segmented"
              items={boardChips.map((chip) => ({
                id: chip.id,
                label: chip.label,
                count: chip.id === boardScope ? null : (boardCounts[chip.id] ?? null),
              }))}
              value={boardScope}
              onChange={setBoardScope}
            />
          </div>
        </SettingsCard>

        <section
          aria-labelledby={filtersHeadingId}
          className="space-y-3 rounded-2xl border border-agent-line-subtle bg-agent-surface-panel p-4"
        >
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h2 id={filtersHeadingId} className="text-sm font-semibold text-agent-ink-primary">
              Filters
            </h2>
            <p className="text-xs text-agent-ink-secondary">
              {filtered.length} of {cards.length} cards shown
            </p>
          </div>

          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
            <div className="space-y-1">
              <label htmlFor="board-search" className="text-xs font-semibold text-agent-ink-primary">
                Search
              </label>
              <div className="relative">
                <Search
                  className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-agent-ink-tertiary"
                  aria-hidden="true"
                />
                <input
                  id="board-search"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  placeholder="Search cards…"
                  aria-label="Search cards"
                  className={`${inputCls} pl-8`}
                />
              </div>
            </div>

            <div className="space-y-1">
              <label htmlFor="board-scope" className="text-xs font-semibold text-agent-ink-primary">
                Board scope
              </label>
              <select
                id="board-scope"
                value={boardScope}
                onChange={(e) => {
                  const nextScope = e.target.value;
                  setBoardScope(nextScope);
                  if (nextScope.startsWith("project:")) {
                    setProjectFilter(nextScope.slice("project:".length));
                  } else if (nextScope === "default") {
                    setProjectFilter("all");
                  }
                }}
                className={inputCls}
                aria-label="Board scope"
              >
                <option value="default">Default board</option>
                {projects.map((p) => (
                  <option key={`proj:${p.id}`} value={`project:${p.id}`}>
                    Project: {projectFilterLabels.get(p.id) ?? p.name}
                  </option>
                ))}
                {companies.map((c) => (
                  <option key={`comp:${c.company_id}`} value={`company:${c.company_id}`}>
                    Company: {c.name || c.company_id}
                  </option>
                ))}
              </select>
            </div>

            <div className="space-y-1">
              <label htmlFor="board-agent-filter" className="text-xs font-semibold text-agent-ink-primary">
                Agent
              </label>
              <select
                id="board-agent-filter"
                value={botFilter}
                onChange={(e) => setBotFilter(e.target.value)}
                className={inputCls}
                aria-label="Filter by agent"
              >
                <option value="all">All agents</option>
                <option value="">Unassigned</option>
                {props.bots.map((b) => (
                  <option key={b.name} value={b.name} title={b.name}>
                    {botRosterLabel(b, botLabelCollisions)}
                  </option>
                ))}
              </select>
            </div>

            <div className="space-y-1">
              <label htmlFor="board-company-filter" className="text-xs font-semibold text-agent-ink-primary">
                Company
              </label>
              <select
                id="board-company-filter"
                value={companyFilter}
                onChange={(e) => {
                  const next = e.target.value;
                  setCompanyFilter(next);
                  // A project from another company cannot be shown together with
                  // a company filter — drop the incompatible project filter.
                  if (next !== "all" && projectFilter !== "all") {
                    const project = projects.find((p) => p.id === projectFilter);
                    if ((project?.companyId ?? null) !== (next || null)) {
                      setProjectFilter("all");
                    }
                  }
                }}
                className={inputCls}
                aria-label="Filter by company"
              >
                <option value="all">All companies</option>
                <option value="">No company</option>
                {companies.map((company) => (
                  <option key={company.company_id} value={company.company_id}>
                    {company.name}
                  </option>
                ))}
              </select>
            </div>

            <div className="space-y-1">
              <label htmlFor="board-project-filter" className="text-xs font-semibold text-agent-ink-primary">
                Project
              </label>
              <div className="flex items-center gap-1">
                <select
                  id="board-project-filter"
                  value={projectFilter}
                  onChange={(e) => setProjectFilter(e.target.value)}
                  className={inputCls}
                  aria-label="Filter by project"
                >
                  <option value="all">All projects</option>
                  <option value="">No project</option>
                  {projects.map((p) => (
                    <option key={p.id} value={p.id}>
                      {projectFilterLabels.get(p.id) ?? p.name}
                    </option>
                  ))}
                  {/*
                    A filter set from a deep link can name a project this list does
                    not carry — the project list failed to load, or the project was
                    deleted after the link was made. Without this option the select
                    would fall back to displaying "All projects" while filtering to
                    one id: the control and the rows it shows would disagree about
                    what is being displayed. The label comes from the board's own
                    cards when they carry the name, and falls back to the raw id
                    rather than to a name nobody sent.
                  */}
                  {projectFilter !== "all" &&
                    projectFilter !== "" &&
                    !projects.some((p) => p.id === projectFilter) && (
                      <option value={projectFilter}>
                        {cards.find((c) => c.projectId === projectFilter && c.projectName)?.projectName ||
                          `project ${projectFilter}`}
                      </option>
                    )}
                </select>
                {/* The board answers "what is queued"; the drill-down answers "what is
                    this project". It appears only on a single-project filter —
                    `""` is the honest *No project* half of the filter, and a link
                    there would have no project to open. */}
                {projectFilter && projectFilter !== "all" && props.onOpenProjectDetails && (
                  <button
                    type="button"
                    onClick={() => props.onOpenProjectDetails?.(projectFilter)}
                    className="shrink-0 rounded-md p-1.5 text-agent-ink-secondary transition-colors dur-fast hover:bg-agent-surface-raised hover:text-agent-ink-primary cursor-pointer"
                    title="Open this project's full read: staff, crew, runs, memory and health"
                    aria-label="Open full project details"
                  >
                    <ExternalLink className="size-3.5" aria-hidden="true" />
                  </button>
                )}
              </div>
            </div>

            <div className="space-y-1">
              <label htmlFor="board-priority-filter" className="text-xs font-semibold text-agent-ink-primary">
                Priority
              </label>
              <select
                id="board-priority-filter"
                value={priorityFilter}
                onChange={(e) => setPriorityFilter(e.target.value)}
                className={inputCls}
                aria-label="Filter by priority"
              >
                <option value="all">Any priority</option>
                <option value="urgent">Urgent</option>
                <option value="high">High</option>
                <option value="medium">Medium</option>
                <option value="low">Low</option>
              </select>
            </div>

            <div className="space-y-1">
              <label htmlFor="board-groupby" className="text-xs font-semibold text-agent-ink-primary">
                Lanes
              </label>
              <select
                id="board-groupby"
                value={groupBy}
                onChange={(e) => setGroupBy(e.target.value as typeof groupBy)}
                className={inputCls}
                aria-label="Group cards into swimlanes"
              >
                <option value="none">Flat board</option>
                <option value="assignee">Lanes: by agent</option>
                <option value="project">Lanes: by project</option>
              </select>
            </div>
          </div>

          {selectedIds.length > 0 && (
            <div className="space-y-2 rounded-xl border border-agent-line-subtle bg-agent-surface-raised p-3">
              <p className="text-xs font-semibold text-agent-ink-primary">
                {selectedIds.length} card(s) selected
              </p>
              <div className="flex flex-wrap items-center gap-2">
                <select
                  className={`${inputCls} !w-auto`}
                  aria-label="Bulk move selection"
                  value=""
                  onChange={(e) => {
                    const to = e.target.value as CardStatus;
                    if (!to) return;
                    const targets = cards.filter((c) =>
                      selectedIds.includes(cardIdentity(c)),
                    );
                    void (async () => {
                      const failed: string[] = [];
                      for (const card of targets) {
                        try {
                          // The same guarded path a single move takes. move()
                          // resolves even when it fails (it reverts the card
                          // and paints the banner), so its failure callback is
                          // what fills the summary; the catch below is only
                          // for an unexpected throw and keeps one card from
                          // aborting the rest.
                          await move(card, to, (reason) =>
                            failed.push(`${card.title || card.id}: ${reason}`),
                          );
                        } catch (e) {
                          failed.push(`${card.title || card.id}: ${errMsg(e)}`);
                        }
                      }
                      setError(
                        failed.length
                          ? `Moved ${targets.length - failed.length} card(s); ${failed.length} reported a problem — ${failed.slice(0, 3).join("; ")}`
                          : null,
                      );
                      setSelectedIds([]);
                    })();
                  }}
                >
                  <option value="">Move {selectedIds.length} card(s) to…</option>
                  {COLUMNS.map((col) => (
                    <option key={col.id} value={col.id}>
                      {col.label}
                    </option>
                  ))}
                </select>
                <select
                  className={`${inputCls} !w-auto`}
                  aria-label="Bulk set company"
                  value={bulkCompany}
                  onChange={(e) => setBulkCompany(e.target.value)}
                >
                  <option value="__unchanged__">Company: unchanged</option>
                  <option value="">Company: none</option>
                  {companies.map((company) => (
                    <option key={company.company_id} value={company.company_id}>
                      {company.name}
                    </option>
                  ))}
                </select>
                <select
                  className={`${inputCls} !w-auto`}
                  aria-label="Bulk set project"
                  value={bulkProject}
                  onChange={(e) => setBulkProject(e.target.value)}
                >
                  <option value="__unchanged__">Project: unchanged</option>
                  <option value="">Project: none</option>
                  {projects.map((project) => (
                    <option key={project.id} value={project.id}>
                      {project.name}
                    </option>
                  ))}
                </select>
                <Btn variant="ghost" onClick={() => void applyBulkScope()}>
                  Apply scope
                </Btn>
              </div>
            </div>
          )}
        </section>

        <section aria-labelledby={cardsHeadingId} className="space-y-3">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h2 id={cardsHeadingId} className="text-sm font-semibold text-agent-ink-primary">
              Cards
            </h2>
            <p className="text-xs text-agent-ink-secondary">
              {filtered.length} shown across {COLUMNS.length} stages. Drag between columns, or use a card&apos;s arrows.
            </p>
          </div>
          <div role="tabpanel" aria-label={`${activeBoardLabel} board`} className="min-w-0">
            <StateBoundary
              loading={loading}
              empty={filtered.length === 0}
              emptyState={
                <EmptyState
                  title={
                    cards.length === 0
                      ? serverBoardNotConfigured
                        ? "No company bootstrapped yet"
                        : "Board is empty"
                      : "No cards match"
                  }
                  hint={
                    cards.length === 0
                      ? serverBoardNotConfigured
                        ? `The Gateway answered: ${serverBoardNotConfigured} Setting up an organization is what fills this board; cards you create here stay in this browser until then.`
                        : "Create the first task above — backlog it, assign a bot, move it across as work happens."
                      : "Loosen the filters."
                  }
                  action={
                    cards.length === 0 ? (
                      <Btn onClick={() => setEditing(emptyCard())}>
                        <Plus className="size-3.5" /> New task
                      </Btn>
                    ) : undefined
                  }
                />
              }
              skeleton={
                <div className="flex gap-3 overflow-hidden">
                  {COLUMNS.slice(0, 4).map((c) => (
                    <div
                      key={c.id}
                      className="w-64 shrink-0 space-y-2 rounded-2xl border border-agent-line-subtle bg-agent-surface-card/50 p-3 animate-pulse"
                    >
                      <div className="h-3 w-1/2 rounded bg-agent-surface-raised" />
                      <div className="h-16 rounded bg-agent-surface-raised" />
                      <div className="h-16 rounded bg-agent-surface-raised" />
                    </div>
                  ))}
                </div>
              }
            >
              <div className="w-full min-w-0 overflow-x-auto pb-4">
                <div className="flex gap-3 items-start w-max min-w-full">
          {COLUMNS.map((col) => {
            const items = filtered.filter((c) => c.status === col.id);
            const wipLimit = wip[col.id];
            return (
              <div
                key={col.id}
                onDragOver={(e) => e.preventDefault()}
                data-column-id={col.id}
                onDrop={() => {
                  if (dragId) {
                    const card = cards.find((c) => cardIdentity(c) === dragId);
                    if (card) move(card, col.id);
                    setDragId(null);
                  }
                }}
                className={`w-56 shrink-0 rounded-2xl border bg-card/40 p-2.5 space-y-2 ${col.id === "blocked" ? "border-agent-status-attention/40" : col.id === "done" ? "border-agent-status-online/30" : "border-border/60"}`}
              >
                <div className="flex items-center gap-1.5 px-1">
                  <p className="text-xs font-bold flex-1 min-w-0 truncate">{col.label}</p>
                  <span
                    className={`shrink-0 text-xs font-bold px-1.5 py-0.5 rounded-full ${wipLimit !== undefined && items.length >= wipLimit ? "bg-destructive/15 text-destructive" : "bg-muted text-muted-foreground"}`}
                    title={wipLimit !== undefined ? `WIP limit ${wipLimit}` : undefined}
                  >
                    {items.length}
                    {wipLimit !== undefined ? `/${wipLimit}` : ""}
                  </span>
                </div>
                <p className="text-xs text-muted-foreground px-1 -mt-1">
                  {col.hint}
                </p>
                {items.map((c, cardIndex) => {
                  const laneKey = laneKeyOf(c);
                  const previousCard = items[cardIndex - 1];
                  const showLane =
                    laneKey !== null &&
                    (previousCard === undefined || laneKeyOf(previousCard) !== laneKey);
                  // One stable reference per durable card: a live re-read may
                  // replace the row object (or its raw id) without changing
                  // which card this is, and the key must not change with it.
                  const identity = cardIdentity(c);
                  return (
                  <React.Fragment key={identity}>
                  {showLane && (
                    <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground/80 px-1 pt-1 truncate">
                      {laneLabel(c)}
                    </p>
                  )}
                  <article
                    key={identity}
                    data-card-id={c.id}
                    data-card-key={identity}
                    draggable
                    onDragStart={() => { interactionRef.current = true; setDragId(identity); }}
                    onDragEnd={() => { setDragId(null); interactionRef.current = false; }}
                    onClick={() => setEditing({ ...c })}
                    className={`relative rounded-xl border bg-card p-2.5 cursor-pointer hover:border-primary/50 hover:shadow transition-all ${dragId === identity ? "opacity-40" : ""} ${c.priority === "urgent" ? "border-l-4 !border-l-destructive" : c.priority === "high" ? "border-l-4 !border-l-agent-status-attention" : "border-border/60"} ${isStale(c) ? "opacity-80 border-dashed" : ""} ${selectedIds.includes(identity) ? "ring-2 ring-primary/60" : ""}`}
                  >
                    {(
                      <button
                        type="button"
                        onClick={(event) => {
                          event.stopPropagation();
                          setSelectedIds((prev) =>
                            prev.includes(identity)
                              ? prev.filter((id) => id !== identity)
                              : [...prev, identity],
                          );
                        }}
                        onKeyDown={(event) => event.stopPropagation()}
                        onKeyUp={(event) => event.stopPropagation()}
                        className="absolute top-2 right-2 z-10 rounded border border-border/60 bg-card p-0.5 text-xs hover:bg-muted cursor-pointer"
                        title={selectedIds.includes(identity) ? "Remove from selection" : "Select for bulk move"}
                        aria-label={selectedIds.includes(identity) ? "Deselect card" : "Select card"}
                      >
                        {selectedIds.includes(identity) ? "☑" : "☐"}
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={(event) => {
                        event.stopPropagation();
                        setEditing({ ...c });
                      }}
                      className="block w-full text-left text-xs font-semibold leading-snug hover:underline cursor-pointer"
                    >
                      {c.title || "(untitled)"}
                    </button>
                    <div className="flex items-center gap-1.5 mt-1.5 flex-wrap">
                      <Badge tone={PRIORITY_TONE[c.priority]}>
                        {c.priority}
                      </Badge>
                      {c.agent && (
                        <EntityLink
                          entity={{ kind: "bot", id: c.agent }}
                          className="text-xs font-medium text-primary hover:underline"
                          title={`Open ${botName(c.agent)}'s profile`}
                          onClickCapture={(e) => e.stopPropagation()}
                        >
                          ◉ {botName(c.agent)}
                        </EntityLink>
                      )}
                      {c.openSessionFor && (
                        <span
                          className="inline-flex items-center gap-0.5 text-xs font-medium text-agent-status-online"
                          title={`A work timer is running (held by ${c.openSessionFor})`}
                        >
                          <Play className="size-2.5" /> {c.openSessionFor}
                        </span>
                      )}
                      {c.timeSpentSeconds > 0 && (
                        <span className="inline-flex items-center gap-0.5 text-xs text-muted-foreground" title="Logged work">
                          <Clock className="size-2.5" /> {fmtDuration(c.timeSpentSeconds)}
                        </span>
                      )}
                      {c.dependencies.length > 0 && (
                        <span className="inline-flex items-center gap-0.5 text-xs text-muted-foreground" title="Depends on these cards">
                          <GitBranch className="size-2.5" /> {c.dependencies.length}
                        </span>
                      )}
                      {c.deadline && (
                        <span
                          className={`inline-flex items-center gap-0.5 text-xs ${overdue(c) ? "text-destructive font-medium" : "text-muted-foreground"}`}
                          title={overdue(c) ? "Past its deadline" : "Deadline"}
                        >
                          <CalendarClock className="size-2.5" />
                          {new Date(c.deadline).toLocaleDateString()}
                        </span>
                      )}
                    </div>
                    {cardCompany(c) && (
                      <button
                        type="button"
                        onClick={(event) => {
                          // The card itself opens the editor; this filters.
                          event.stopPropagation();
                          setCompanyFilter(cardCompany(c) || "all");
                        }}
                        onKeyDown={(event) => event.stopPropagation()}
                        onKeyUp={(event) => event.stopPropagation()}
                        className="block text-xs text-muted-foreground hover:text-primary mt-1 truncate w-full text-left cursor-pointer"
                        title="Filter this board by company"
                      >
                        🏢 {companyName(cardCompany(c))}
                      </button>
                    )}
                    {(c.projectId || c.projectName) && (
                      /*
                        The card's project label is inert text today: the board
                        names a project on every card, and "a project named
                        anywhere can be opened from there" — the filter already
                        offers its own control. Withheld for a card that carries
                        only a `projectName` and no id: there would be nothing
                        to open, and pointing at an empty query is worse than
                        not offering it.
                      */
                      c.projectId && props.onOpenProjectDetails ? (
                        <button
                          type="button"
                          onClick={(event) => {
                            // The card itself opens the editor; this must not.
                            event.stopPropagation();
                            props.onOpenProjectDetails?.(c.projectId as string);
                          }}
                          /*
                            A control inside the clickable card has to keep its
                            keypresses to itself: `onKeyDown` bubbles, so an
                            Enter pressed on this button would otherwise ALSO
                            run the card's own activation and open the editor
                            beside the project read.
                          */
                          onKeyDown={(event) => event.stopPropagation()}
                          onKeyUp={(event) => event.stopPropagation()}
                          className="block text-xs text-muted-foreground hover:text-primary mt-1 truncate w-full text-left cursor-pointer"
                          title={`Open this project's full read: crew, room, board, memory, skills and company`}
                        >
                          📁 {projectName(c)}
                        </button>
                      ) : (
                        <p className="text-xs text-muted-foreground mt-1 truncate">📁 {projectName(c)}</p>
                      )
                    )}
                    {c.status === "blocked" && c.blockedReason && (
                      <p className="text-xs text-agent-status-attention mt-1 line-clamp-2">
                        ⛔ {c.blockedReason}
                      </p>
                    )}
                    {/* Progress is stored on the card. It is absent (not 0)
                        when nobody recorded it, so an unrecorded card says so
                        rather than drawing a measured "0%" bar. */}
                    <div className="flex items-center gap-2 mt-2">
                      {c.progress === null ? (
                        <span className="text-xs text-muted-foreground">
                          progress not recorded
                        </span>
                      ) : (
                        <>
                          <div
                            className="flex-1 h-1.5 rounded-full bg-muted overflow-hidden"
                            title={`${c.progress}% complete — entered by you`}
                          >
                            <div
                              className="h-full rounded-full bg-primary"
                              style={{
                                width: `${Math.min(100, Math.max(0, c.progress))}%`,
                              }}
                            />
                          </div>
                          <span className="text-xs font-mono text-muted-foreground">
                            {c.progress}%
                          </span>
                        </>
                      )}
                    </div>
                    <div className="flex items-center gap-1 mt-1.5">
                      <span className="flex-1" />
                      <button
                        type="button"
                        aria-label={`Move "${c.title || c.id}" back`}
                        title={`Move "${c.title || c.id}" back`}
                        disabled={busyCard === identity}
                        onClick={(e) => {
                          e.stopPropagation();
                          const i = COLUMNS.findIndex((x) => x.id === c.status);
                          const previousColumn = COLUMNS[i - 1];
                          if (i > 0 && previousColumn) move(c, previousColumn.id);
                        }}
                        className="p-1 rounded hover:bg-muted text-muted-foreground disabled:opacity-30"
                      >
                        <ChevronLeft className="size-3.5" aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        aria-label={`Move "${c.title || c.id}" forward`}
                        title={`Move "${c.title || c.id}" forward`}
                        disabled={busyCard === identity}
                        onClick={(e) => {
                          e.stopPropagation();
                          const i = COLUMNS.findIndex((x) => x.id === c.status);
                          const nextColumn = COLUMNS[i + 1];
                          if (i < COLUMNS.length - 1 && nextColumn)
                            move(c, nextColumn.id);
                        }}
                        className="p-1 rounded hover:bg-muted text-muted-foreground disabled:opacity-30"
                      >
                        <ChevronRight className="size-3.5" aria-hidden="true" />
                      </button>
                      {busyCard === identity && (
                        <span className="text-xs text-muted-foreground">
                          saving…
                        </span>
                      )}
                    </div>
                  </article>
                  </React.Fragment>
                  );
                })}
                {items.length === 0 && (
                  <p className="text-xs text-muted-foreground text-center py-3">
                    Drop cards here
                  </p>
                )}
              </div>
            );
                })}
                </div>
              </div>
            </StateBoundary>
          </div>
        </section>

      {editing && (
        <Modal
          title="Edit task"
          subtitle={
            editing.serverId
              ? "Mirrored from the server board, which owns this card's stage"
              : undefined
          }
          className="max-w-2xl bg-card border-l border-border shadow-2xl h-full flex flex-col"
          onClose={() => setEditing(null)}
          footer={
            <div className="flex items-center gap-2 w-full">
              <Btn onClick={() => void saveEditing(editing)}>Save task</Btn>
              <Btn variant="ghost" onClick={() => setEditing(null)}>
                Cancel
              </Btn>
              <Btn variant="ghost" onClick={() => void duplicateCard(editing)}>
                <Layers className="size-3.5" /> Duplicate
              </Btn>
              <span className="flex-1" />
              {!editing.serverCompanyId && (
                <Btn variant="danger" onClick={() => removeEditing(editing)}>
                  <Trash2 className="size-3.5" /> Delete
                </Btn>
              )}
            </div>
          }
        >
          <div className="space-y-4">
            <Field label="Title">
              <input
                value={editing?.title ?? ""}
                onChange={(e) =>
                  setEditing((prev) =>
                    prev ? { ...prev, title: e.target.value } : prev,
                  )
                }
                placeholder="What needs doing?"
                className={`${inputCls} font-semibold`}
              />
            </Field>
            <Field label="Description">
              <textarea
                value={editing?.description ?? ""}
                onChange={(e) =>
                  setEditing((prev) =>
                    prev ? { ...prev, description: e.target.value } : prev,
                  )
                }
                rows={3}
                placeholder="Details, acceptance criteria…"
                className={inputCls}
              />
            </Field>
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
              <Field label="Stage">
                {/*
                  A native select: Tab reaches it, arrow keys change it, and
                  the browser owns the popup. The options are limited to the
                  stages the card's board owner can actually hold, so a choice
                  that cannot persist is not offered in the first place.
                */}
                <select
                  id="card-stage"
                  name="stage"
                  aria-label="Stage"
                  value={editing?.status ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev
                        ? { ...prev, status: e.target.value as Card["status"] }
                        : prev,
                    )
                  }
                  className={inputCls}
                >
                  {stageOptionsFor(editing).map((col) => (
                    <option key={col.id} value={col.id}>
                      {col.label}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label="Priority">
                <select
                  value={editing?.priority ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev
                        ? {
                            ...prev,
                            priority: e.target.value as Card["priority"],
                          }
                        : prev,
                    )
                  }
                  className={inputCls}
                >
                  <option value="low">Low</option>
                  <option value="medium">Medium</option>
                  <option value="high">High</option>
                  <option value="urgent">Urgent</option>
                </select>
              </Field>
              <Field label="Agent">
                <select
                  value={editing?.agent ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev ? { ...prev, agent: e.target.value || null } : prev,
                    )
                  }
                  className={inputCls}
                >
                  <option value="">Unassigned</option>
                  {props.bots.map((b) => (
                    <option key={b.name} value={b.name}>
                      {b.display_name}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label="Estimate (hours)" hint="The effort this card is expected to take.">
                <input
                  value={editing?.estimateHours ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev
                        ? {
                            ...prev,
                            estimateHours:
                              e.target.value.trim() === "" ? null : Number(e.target.value),
                          }
                        : prev,
                    )
                  }
                  inputMode="decimal"
                  placeholder="e.g. 4"
                  className={inputCls}
                />
              </Field>
              {(() => {
                // Company is derived from the project. The project dropdown
                // only offers projects that fit the currently selected company,
                // so the two controls can never disagree.
                const scopeCompany =
                  editing?.companyId ?? editing?.serverCompanyId ?? null;
                const available = projectsForCompany(scopeCompany, projects);
                const current = projects.find((p) => p.id === editing?.projectId);
                const options =
                  current && !available.some((p) => p.id === current.id)
                    ? [current, ...available]
                    : available;
                const impliedCompany = companyForProject(
                  editing?.projectId ?? null,
                  projects,
                );
                return (
                  <>
                    <Field label="Company">
                      <select
                        value={scopeCompany ?? ""}
                        onChange={(e) => {
                          const next = e.target.value || null;
                          setEditing((prev) => {
                            if (!prev) return prev;
                            const project = projects.find((p) => p.id === prev.projectId);
                            const fits = projectFitsCompany(
                              project?.companyId ?? null,
                              next,
                            );
                            return {
                              ...prev,
                              companyId: next,
                              // A project from another company cannot stay.
                              projectId: fits ? prev.projectId : null,
                              projectName: fits ? prev.projectName : "",
                            };
                          });
                        }}
                        className={inputCls}
                      >
                        <option value="">No company (standalone)</option>
                        {companies.map((company) => (
                          <option key={company.company_id} value={company.company_id}>
                            {company.name}
                          </option>
                        ))}
                      </select>
                    </Field>
                    <Field
                      label={
                        scopeCompany
                          ? `Project in ${companyName(scopeCompany)}`
                          : "Project (standalone only)"
                      }
                    >
                      <select
                        value={editing?.projectId ?? ""}
                        onChange={(e) => {
                          const p = projects.find((x) => x.id === e.target.value);
                          setEditing((prev) =>
                            prev
                              ? {
                                  ...prev,
                                  projectId: e.target.value || null,
                                  projectName: p ? p.name : "",
                                  // Selecting a project auto-selects its company;
                                  // a standalone project clears the company.
                                  companyId: companyForProject(
                                    e.target.value || null,
                                    projects,
                                  ),
                                }
                              : prev,
                          );
                        }}
                        className={inputCls}
                      >
                        <option value="">No project</option>
                        {options.map((p) => (
                          <option key={p.id} value={p.id}>
                            {p.name}
                            {p.companyId ? ` — ${companyName(p.companyId)}` : " — standalone"}
                          </option>
                        ))}
                      </select>
                      <p className="mt-1 text-xs text-muted-foreground">
                        {impliedCompany
                          ? `Company auto-filled from the project: ${companyName(impliedCompany)}.`
                          : scopeCompany
                            ? "Company-level task — no specific project."
                            : "Standalone task — no company selected."}
                      </p>
                    </Field>
                  </>
                );
              })()}
            </div>
            {editing?.serverId && (
              <div className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-2">
                <div className="flex items-center gap-1.5 text-xs uppercase tracking-wide text-muted-foreground">
                  <Timer className="size-3" /> Work time
                  <span className="flex-1" />
                  <span className="font-bold text-foreground normal-case">
                    {fmtDuration(editing.timeSpentSeconds)}
                  </span>
                </div>
                <div className="flex items-center gap-2 flex-wrap">
                  {editing.openSessionFor ? (
                    <Btn onClick={() => void stopWork(editing)}>
                      <Square className="size-3.5" /> Stop timer
                    </Btn>
                  ) : (
                    <Btn onClick={() => void startWork(editing)}>
                      <Play className="size-3.5" /> Start timer
                    </Btn>
                  )}
                  <input
                    value={logMinutes}
                    onChange={(e) => setLogMinutes(e.target.value)}
                    inputMode="numeric"
                    aria-label="Minutes to log"
                    className={`${inputCls} !w-24`}
                    placeholder="30"
                  />
                  <Btn variant="ghost" onClick={() => void logTime(editing)}>
                    <Clock className="size-3.5" /> Log minutes
                  </Btn>
                </div>
              </div>
            )}

            <Field
              label="Add a comment"
              hint="Saved to the card timeline when you press Save task."
            >
              <textarea
                className={inputCls}
                rows={2}
                value={commentDraft}
                onChange={(e) => setCommentDraft(e.target.value)}
                placeholder="Leave a note for the team…"
              />
            </Field>

            {editing && editing.history.length > 0 && (
              <div className="rounded-xl border border-border/60 bg-card/40 p-3 space-y-1">
                <div className="flex items-center gap-1.5 text-xs uppercase tracking-wide text-muted-foreground">
                  <ListChecks className="size-3" /> Card timeline
                </div>
                <ol className="space-y-0.5">
                  {[...editing.history].reverse().slice(0, 30).map((entry, index) => (
                    <li key={index} className="text-xs text-muted-foreground flex gap-2">
                      <span className="shrink-0 tabular-nums">
                        {entry.at ? new Date(entry.at).toLocaleString() : ""}
                      </span>
                      <span className="min-w-0">{entry.text}</span>
                    </li>
                  ))}
                </ol>
              </div>
            )}

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <Field
                label="Progress (%)"
                hint="Percent complete, stored on the card (the server keeps it too)."
              >
                <div className="flex items-center gap-2">
                  <input
                    type="range"
                    min={0}
                    max={100}
                    value={editing?.progress ?? 0}
                    onChange={(e) =>
                      setEditing((prev) =>
                        prev
                          ? { ...prev, progress: Number(e.target.value) }
                          : prev,
                      )
                    }
                    className="flex-1"
                    aria-label="Progress percent"
                  />
                  <span className="text-xs font-mono w-10 text-right">
                    {editing?.progress === null ? "—" : `${editing.progress}%`}
                  </span>
                </div>
              </Field>
              <Field label="Deadline">
                <input
                  type="date"
                  value={editing?.deadline ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev ? { ...prev, deadline: e.target.value } : prev,
                    )
                  }
                  className={inputCls}
                />
              </Field>
            </div>
            {editing?.status === "blocked" && (
              <Field label="What's blocking it? (required)">
                <input
                  value={editing.blockedReason ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev ? { ...prev, blockedReason: e.target.value } : prev,
                    )
                  }
                  placeholder="Waiting on API keys…"
                  className={`${inputCls} border-agent-status-attention/50`}
                />
              </Field>
            )}
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <Field label="Depends on (one per line)">
                <textarea
                  value={editing?.dependencies.join("\n") ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev
                        ? {
                            ...prev,
                            dependencies: e.target.value
                              .split("\n")
                              .map((s) => s.trim())
                              .filter(Boolean),
                          }
                        : prev,
                    )
                  }
                  rows={2}
                  placeholder="CARD-123&#10;API design"
                  className={`${inputCls} font-mono text-xs`}
                />
              </Field>
              <Field label="Files (one per line)">
                <textarea
                  value={editing?.files.join("\n") ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev
                        ? {
                            ...prev,
                            files: e.target.value
                              .split("\n")
                              .map((s) => s.trim())
                              .filter(Boolean),
                          }
                        : prev,
                    )
                  }
                  rows={2}
                  placeholder="outputs/report.pdf&#10;backend/auth.py"
                  className={`${inputCls} font-mono text-xs`}
                />
              </Field>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <Field label="Evidence of completion">
                <textarea
                  value={editing?.evidence ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev ? { ...prev, evidence: e.target.value } : prev,
                    )
                  }
                  rows={2}
                  placeholder="commit abc123, test report…"
                  className={inputCls}
                />
              </Field>
              <Field label="Tests">
                <textarea
                  value={editing?.tests ?? ""}
                  onChange={(e) =>
                    setEditing((prev) =>
                      prev ? { ...prev, tests: e.target.value } : prev,
                    )
                  }
                  rows={2}
                  placeholder="pytest -q → 42 passed"
                  className={inputCls}
                />
              </Field>
            </div>
            <Field
              label="Acceptance criteria"
              hint="Definition of done, stored on the card."
            >
              <textarea
                value={editing?.acceptance ?? ""}
                onChange={(e) =>
                  setEditing((prev) =>
                    prev ? { ...prev, acceptance: e.target.value } : prev,
                  )
                }
                rows={2}
                placeholder="What must be true for this to count as done?"
                className={inputCls}
              />
            </Field>
            <p className="text-xs text-muted-foreground inline-flex items-center gap-1">
              <User className="size-3" aria-hidden="true" />
              Created{" "}
              {editing?.createdAt
                ? new Date(editing.createdAt).toLocaleString()
                : ""}
              {editing.serverId &&
                " · mirrored from the server board, which owns this card's stage"}
            </p>
          </div>
        </Modal>
      )}
      {recurringOpen && (
        <Modal
          title="Recurring cards"
          subtitle="Definitions the server turns into fresh cards on their schedule"
          onClose={() => setRecurringOpen(false)}
          footer={
            <div className="flex w-full items-center gap-2">
              <Btn variant="ghost" onClick={() => setRecurringOpen(false)}>
                Close
              </Btn>
            </div>
          }
        >
          <div className="space-y-3">
            <div className="flex items-end gap-2">
              <Field label="Title">
                <input
                  className={inputCls}
                  value={recurringDraft.title}
                  onChange={(e) =>
                    setRecurringDraft((d) => ({ ...d, title: e.target.value }))
                  }
                  placeholder="Weekly review"
                />
              </Field>
              <Field label="Every (hours)">
                <input
                  className={inputCls}
                  type="number"
                  min={1}
                  inputMode="numeric"
                  value={recurringDraft.everySeconds / 3600}
                  onChange={(e) =>
                    setRecurringDraft((d) => ({
                      ...d,
                      everySeconds:
                        Math.max(1, Number(e.target.value) || 1) * 3600,
                    }))
                  }
                />
              </Field>
              <Btn
                onClick={() =>
                  void (async () => {
                    if (!recurringDraft.title.trim()) {
                      setError("A recurring card needs a title.");
                      return;
                    }
                    try {
                      await createRecurringCard(boardScope, {
                        title: recurringDraft.title.trim(),
                        everySeconds: recurringDraft.everySeconds,
                      });
                      setRecurringDraft({ title: "", everySeconds: 86400 });
                      await loadRecurring();
                    } catch (e) {
                      setError(`Could not create recurring card: ${errMsg(e)}`);
                    }
                  })()
                }
              >
                <Plus className="size-3.5" /> Add
              </Btn>
            </div>
            {recurring.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                No recurring definitions on this board yet.
              </p>
            ) : (
              <ul className="divide-y divide-border/60 rounded-xl border border-border/60">
                {recurring.map((def) => (
                  <li key={def.id} className="flex items-center gap-2 p-2 text-sm">
                    <span className="flex-1 truncate">{def.title}</span>
                    <span className="text-xs text-muted-foreground">
                      every{" "}
                      {Math.round(
                        Number(def.trigger["every_seconds"] ?? 0) / 3600,
                      )}
                      h
                    </span>
                    <Btn
                      variant="ghost"
                      onClick={() =>
                        void (async () => {
                          try {
                            await instantiateRecurringCard(def.id, boardScope);
                            await load(boardScope, { refresh: true });
                          } catch (e) {
                            setError(`Could not instantiate: ${errMsg(e)}`);
                          }
                        })()
                      }
                    >
                      Run now
                    </Btn>
                    <Btn
                      variant="danger"
                      onClick={() =>
                        void (async () => {
                          try {
                            await deleteRecurringCard(def.id, boardScope);
                            await loadRecurring();
                          } catch (e) {
                            setError(`Could not delete: ${errMsg(e)}`);
                          }
                        })()
                      }
                    >
                      Delete
                    </Btn>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </Modal>
      )}
      </div>
    </div>
  );
}

/**
 * Stage options the owner of a card's board can actually hold.
 *
 * The company aggregate accepts its six TaskStatus columns; the Kanban plugin
 * accepts every column this board renders. The card's current stage is always
 * kept so the control shows the real value even when it is not otherwise
 * offered (an old mirror can sit in a local-only stage).
 */
function stageOptionsFor(card: Card | null): typeof COLUMNS {
  if (!card?.serverCompanyId) return COLUMNS;
  const companyStages: CardStatus[] = [
    "backlog",
    "todo",
    "in_progress",
    "blocked",
    "review",
    "done",
  ];
  return COLUMNS.filter(
    (column) => companyStages.includes(column.id) || column.id === card.status,
  );
}

function CardEditor(props: {
  card: Card;
  bots: BoardBot[];
  projects: BoardProject[];
  onClose: () => void;
  onSave: (c: Card) => void;
  onDelete: (id: string) => void;
}) {
  const [c, setC] = useState<Card>(props.card);
  const set = (patch: Partial<Card>) => setC((prev) => ({ ...prev, ...patch }));
  const list = (v: string) =>
    v
      .split("\n")
      .map((s) => s.trim())
      .filter(Boolean);

  return (
    <Modal title="Edit task" onClose={props.onClose}>
      <div className="absolute inset-0 bg-black/50" onClick={props.onClose} />
      <div className="relative w-full max-w-2xl max-h-[88vh] bg-card border border-border rounded-2xl elev-3 flex flex-col overflow-hidden">
        <div className="p-4 border-b border-border/60 flex items-center gap-2">
          <p className="text-sm font-bold flex-1">Task details</p>
          {c.serverId && <Badge tone="blue">synced with server</Badge>}
          <button
            type="button"
            onClick={props.onClose}
            className="p-1.5 rounded-lg hover:bg-muted text-muted-foreground"
            aria-label="Close"
          >
            <X className="size-4" />
          </button>
        </div>
        <div className="flex-1 overflow-y-auto p-4 space-y-3">
          <Field label="Title">
            <input
              value={c.title}
              onChange={(e) => set({ title: e.target.value })}
              placeholder="What needs doing?"
              autoFocus
              className={`${inputCls} font-semibold`}
            />
          </Field>
          <Field label="Description">
            <textarea
              value={c.description}
              onChange={(e) => set({ description: e.target.value })}
              rows={3}
              placeholder="Details, acceptance criteria…"
              className={inputCls}
            />
          </Field>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
            <Field label="Stage">
              <select
                value={c.status}
                onChange={(e) =>
                  set({ status: e.target.value as Card["status"] })
                }
                className={inputCls}
              >
                {COLUMNS.map((col) => (
                  <option key={col.id} value={col.id}>
                    {col.label}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Priority">
              <select
                value={c.priority}
                onChange={(e) =>
                  set({ priority: e.target.value as Card["priority"] })
                }
                className={inputCls}
              >
                <option value="low">Low</option>
                <option value="medium">Medium</option>
                <option value="high">High</option>
                <option value="urgent">Urgent</option>
              </select>
            </Field>
            <Field label="Agent">
              <select
                value={c.agent || ""}
                onChange={(e) => set({ agent: e.target.value || null })}
                className={inputCls}
              >
                <option value="">Unassigned</option>
                {props.bots.map((b) => (
                  <option key={b.name} value={b.name}>
                    {b.display_name}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Project">
              <select
                value={c.projectId || ""}
                onChange={(e) => {
                  const p = props.projects.find((x) => x.id === e.target.value);
                  set({
                    projectId: e.target.value || null,
                    projectName: p ? p.name : "",
                  });
                }}
                className={inputCls}
              >
                <option value="">No project</option>
                {props.projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            </Field>
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <Field
              label="Progress (%)"
              hint="Percent complete, stored on the card (the server keeps it too)."
            >
              <div className="flex items-center gap-2">
                <input
                  type="range"
                  min={0}
                  max={100}
                  // The slider needs a position, so an unrecorded card shows
                  // the slider at 0 — but the field stays `null` until it is
                  // moved, so "0%" is never stored or claimed as a reading.
                  value={c.progress ?? 0}
                  onChange={(e) => set({ progress: Number(e.target.value) })}
                  className="flex-1"
                  aria-label="Progress percent"
                />
                <span className="text-xs font-mono w-10 text-right">
                  {c.progress === null ? "—" : `${c.progress}%`}
                </span>
              </div>
            </Field>
            <Field label="Deadline">
              <input
                type="date"
                value={c.deadline}
                onChange={(e) => set({ deadline: e.target.value })}
                className={inputCls}
              />
            </Field>
          </div>
          {c.status === "blocked" && (
            <Field label="What's blocking it? (required)">
              <input
                value={c.blockedReason}
                onChange={(e) => set({ blockedReason: e.target.value })}
                placeholder="Waiting on API keys…"
                className={`${inputCls} border-agent-status-attention/50`}
              />
            </Field>
          )}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <Field label="Depends on (one per line)">
              <textarea
                value={c.dependencies.join("\n")}
                onChange={(e) => set({ dependencies: list(e.target.value) })}
                rows={2}
                placeholder="CARD-123&#10;API design"
                className={`${inputCls} font-mono text-xs`}
              />
            </Field>
            <Field label="Files (one per line)">
              <textarea
                value={c.files.join("\n")}
                onChange={(e) => set({ files: list(e.target.value) })}
                rows={2}
                placeholder="outputs/report.pdf&#10;backend/auth.py"
                className={`${inputCls} font-mono text-xs`}
              />
            </Field>
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <Field label="Evidence of completion">
              <textarea
                value={c.evidence}
                onChange={(e) => set({ evidence: e.target.value })}
                rows={2}
                placeholder="commit abc123, test report…"
                className={inputCls}
              />
            </Field>
            <Field label="Tests">
              <textarea
                value={c.tests}
                onChange={(e) => set({ tests: e.target.value })}
                rows={2}
                placeholder="pytest -q → 42 passed"
                className={inputCls}
              />
            </Field>
          </div>
          {c.history.length > 0 && (
            <div>
              <p className="text-xs font-semibold mb-1.5 inline-flex items-center gap-1">
                <Flag className="size-3" /> History
              </p>
              <div className="space-y-1 max-h-32 overflow-y-auto">
                {[...c.history]
                  .reverse()
                  .slice(0, 20)
                  .map((h, i) => (
                    <p key={i} className="text-xs text-muted-foreground">
                      <span className="font-mono">
                        {h.at
                          ? new Date(h.at).toLocaleString()
                          : "time not recorded"}
                      </span>
                      {" — "}
                      {h.text}
                    </p>
                  ))}
              </div>
            </div>
          )}
          <p className="text-xs text-muted-foreground inline-flex items-center gap-1">
            <User className="size-3" aria-hidden="true" />
            {/* The source shape here is pinned by src/lib/text-encoding.test.mjs
                (an owner-maintained mojibake guard for exactly this line), so
                the `""` fallback is kept. It is now effectively dead: the real
                fabrication was upstream, where `serverToCard` stamped a server
                card with `new Date()`, and that is fixed in lib/kanban-board.ts
                — a server card now carries the server's own `created_at`. */}
            Created {c.createdAt ? new Date(c.createdAt).toLocaleString() : ""}
            {c.serverId &&
              " · mirrored from the server board, which owns this card's stage"}
          </p>
        </div>
        <div className="p-3 border-t border-border/60 flex gap-2">
          <Btn onClick={() => props.onSave(c)}>Save task</Btn>
          <Btn variant="ghost" onClick={props.onClose}>
            Cancel
          </Btn>
          <span className="flex-1" />
          <Btn variant="danger" onClick={() => props.onDelete(c.id)}>
            <Trash2 className="size-3.5" /> Delete
          </Btn>
        </div>
      </div>
    </Modal>
  );
}
