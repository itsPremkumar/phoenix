"use client";
import { useNoticeTimer } from "@/lib/use-notice";

import type React from "react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { FolderPicker } from "@/components/common/FolderPicker";
import { createWorkspaceDir, listWorkspaceDir, validateWorkspacePath } from "@/lib/workspace-fs";
import { DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import {
  listProjects,
  createProject,
  updateProject,
  ensureProjectFolder,
  archiveProject,
  restoreProject,
  deleteProject,
  projectThreads,
  conversationAgentLabel,
  conversationMessageCountLabel,
  listProjectAgents,
  confirmProjectAgents,
  attachProjectAgents,
  detachProjectAgent,
  updateCollaboration,
  getProjectTemplate,
  PROJECT_TEMPLATES,
  type Project,
  type ProjectAgentInput,
  type ProjectMember,
  type ProjectThread,
  projectWorkspaceFolder,
} from "@/lib/projects";
import { createThread } from "@/lib/api";
import { postToRoom } from "@/lib/comm";
import { moveThread } from "@/lib/threads-ext";
import { listCompanies, type CompanySummary } from "@/lib/company";
import type { Thread } from "@/types/chat";
import {
  EmptyState,
  ErrorBox,
  Notice,
  Btn,
  Badge,
  Field,
  LoadingRows,
  UnavailableNotice,
  inputCls,
} from "@/components/ui";
import {
  PageHeader,
  PageTabs,
  MasterDetail,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { followVisibility } from "@/lib/visibility";
import { errMsg } from "@/lib/http";
import { absoluteStamp, relTime } from "@/lib/time";
import {
  Plus,
  Archive,
  ArchiveRestore,
  Trash2,
  RefreshCw,
  Pencil,
  Users,
  UserPlus,
  X,
  Sparkles,
  MessagesSquare,
  MessageSquareText,
  Hash,
  ChevronRight,
  Settings2,
  CheckCheck,
  Building2,
  LayoutGrid,
  Brain,
  Folder,
  FileText,
  ArrowLeft,
  Share2,
  MessageSquarePlus,
} from "lucide-react";
import { ProjectCrewPanel } from "@/components/projects/ProjectCrewPanel";
import { ProjectOverviewPanel } from "@/components/sections/ProjectOverviewPanel";
import { ProjectInspectorSection } from "@/components/sections/ProjectInspectorSection";
import Link from "@/components/Link";
import {
  ensureProjectRoom,
  projectCompanyIndex,
  projectRooms,
  PROJECT_CONVERSATION_SCOPE_NOTE,
  PROJECT_PANELS_COLLAPSED,
  projectPanelsFromUrl,
  projectPanelUrl,
  selectProjectPanel,
  toggleProjectPanels,
  type ProjectCompanyRef,
  type InspectorTab,
  type ProjectPanelsState,
  type ProjectRoomsView,
} from "@/lib/project-hub";
import { projectStatusText} from "@/lib/chat-shell";
import { botDetailUrl, boardViewUrl, companyViewUrl, projectViewUrl, roomViewUrl } from "@/lib/workspace-view";
import { ProjectCard } from "@/components/projects/ProjectCard";
import { ProjectDetailHeader } from "@/components/projects/ProjectDetailHeader";
import { ProjectRelationRow, type ProjectRelation } from "@/components/projects/ProjectRelationRow";
import { ProjectSummaryStrip, type ProjectSummary } from "@/components/projects/ProjectSummaryStrip";
import { initials, partialCount, presentationRows, projectStatusDotClass } from "@/components/projects/project-presentation";

export interface ProjectBot {
  name: string;
  display_name: string;
}

/**
 * One conversation row of a project's list.
 *
 * Built from both reads: the project's own record is the project-wide
 * authority, and the workspace thread list fills in rows (and bot metadata) it
 * has not loaded yet. `messageCount` is null when no read reported a count -
 * never zero, which is a measured empty conversation.
 */
interface ProjectConversationListRow {
  threadId: string;
  title: string;
  botName: string | null;
  messageCount: number | null;
  updatedAt: string;
  /** Whether the project's own record carries this conversation. */
  recorded: boolean;
}

/**
 * Which kind of project this is, from what the server reported.
 *
 * A project is not "a single project" or a "group project" by its name or its
 * instructions — the crew layer decides it. The membership roster
 * (`GET /projects/{id}/presence`) is that authority, and a shared group room
 * is ensured once the crew reaches two agents, so:
 *
 *  - `crew`    — two or more agents attached: a shared room is available.
 *  - `solo`    — exactly one agent: real membership, no shared room yet.
 *  - `empty`   — nobody attached.
 *  - `unknown` — the roster read failed or has not answered, which is NOT the
 *                same claim as "this project has no crew".
 *
 * "unknown" is the state that matters: rendering a failed read as `solo` would
 * make an unreadable project look like a deliberately single-agent one.
 */
type ProjectShape = "crew" | "solo" | "empty" | "unknown";

const SHAPE_META: Record<ProjectShape, { label: string; tone: "purple" | "cyan" | "gray" | "amber"; title: string }> = {
  crew: { label: "team crew", tone: "purple", title: "Two or more agents attached — a shared group room is available." },
  solo: { label: "single agent", tone: "cyan", title: "Exactly one agent attached — a shared room opens when a second joins." },
  empty: { label: "no agents", tone: "gray", title: "No agents are attached to this project." },
  unknown: { label: "crew unknown", tone: "amber", title: "The project roster could not be read, so this is unknown — not empty." },
};

/**
 * The domains inside one project's detail pane.
 *
 * The pane used to be one uninterrupted column of seven cards; each domain is
 * now one tab over the same cards, in the order they were already read.
 */
type DetailTab = "overview" | "crew" | "details" | "work" | "messages" | "operations";

const DETAIL_TABS: ReadonlyArray<{ id: DetailTab; label: string }> = [
  { id: "overview", label: "Overview" },
  { id: "crew", label: "Crew" },
  { id: "details", label: "Details" },
  { id: "work", label: "Work" },
  { id: "messages", label: "Messages" },
  { id: "operations", label: "Operations" },
];

const detailTabLabel = (id: DetailTab): string =>
  DETAIL_TABS.find((entry) => entry.id === id)?.label ?? id;

/**
 * One rendered detail tab panel.
 *
 * `PageTabs` owns the tablist and emits no DOM ids, so each panel is named by
 * the same label table the tabs read from instead of a duplicated string.
 */
function DetailPanel(props: { tab: DetailTab; active: DetailTab; children: React.ReactNode }) {
  if (props.tab !== props.active) return null;
  return (
    <div role="tabpanel" aria-label={detailTabLabel(props.tab)} className="space-y-3">
      {props.children}
    </div>
  );
}

/**
 * Whether one roster row matches the staffing search box.
 *
 * Substring on the handle *or* the display name, so `data` finds both
 * "Data Analyst" and `@data-analyst`. An empty query matches everything —
 * a search box nobody has typed in must not hide the roster it exists to find.
 */
const botMatchesQuery = (bot: ProjectBot, query: string): boolean => {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  return bot.name.toLowerCase().includes(needle) || bot.display_name.toLowerCase().includes(needle);
};

/**
 * The staffing rows to render: filtered by the search box, staged agents first.
 *
 * A roster of a hundred-plus agents behind a single field is what made the
 * picker unusable, and sorting the already-selected rows to the top is what
 * keeps a choice visible while you keep adding — otherwise every further search
 * pushes what you picked below the fold with no way to see it.
 */
const staffRows = (bots: ProjectBot[], query: string, selected: string[]): ProjectBot[] => {
  const staged = new Set(selected);
  return bots
    .filter((bot) => botMatchesQuery(bot, query))
    .slice()
    .sort((a, b) => Number(staged.has(b.name)) - Number(staged.has(a.name)));
};

/** The refresh interval for the project list, in milliseconds. */
const PROJECT_REFRESH_MS = 15000;

export function ProjectsSection(props: {
  onOpenThread: (id: string) => void;
  /** All known conversations (server list, carries bot + project links). */
  threads: Thread[];
  bots: ProjectBot[];
  /**
   * Re-read the parent's thread list. Moving a conversation between projects
   * changes the header project picker and the chat sidebar grouping, so the
   * owning view must refresh instead of keeping a stale scope.
   */
  onThreadsChanged?: () => void;
  /**
   * Open the live per-project control surface for this project.
   *
   * Without this, the deep per-project state (war-room, RSI, perpetual, canary,
   * blueprints) is only reachable from the Workforce view, which keeps its own
   * project dropdown and defaults it to the FIRST project in the list — so
   * opening a project here and then hunting for its state lands you on someone
   * else's project. The view owner must select this project, not just switch.
   */
  onOpenLiveProject?: (projectId: string) => void;
  /**
   * A request from another surface (chat header, conversation footer, sidebar
   * group, a Companies row …) to open this project's full read.
   *
   * It is a *request*, not a mirror of local state: the owner switches the view
   * and hands over the id, and the section opens it on the next render.
   */
  openProjectRequest?: { projectId: string; nonce: number; tab?: InspectorTab } | null;
  /** Acknowledge the request above, so it cannot re-fire on the next mount. */
  onOpenProjectRequestHandled?: () => void;
  /**
   * Open one of this project's message rooms in the Messages view.
   */
  onOpenRoom?: (name: string) => void;
  /** Open this project's board in the Kanban view, filtered to it. */
  onOpenProjectBoard?: (projectId: string) => void;
  /** Open the company this project is linked to. */
  onOpenCompany?: (companyId: string) => void;
}) {
  const [projects, setProjects] = useState<Project[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** Destructive-action confirmation rendered by the app's ConfirmDialog. */
  const [confirm, setConfirm] = useState<null | {
    title: string;
    description?: string;
    confirmLabel: string;
    destructive?: boolean;
    run: () => Promise<unknown>;
  }>(null);
  const [name, setName] = useState("");
  /**
   * The selected project, or null.
   *
   * The name is kept from the original expandable card because the selection
   * drives the same detail body: one project at a time, read live, with the
   * list still beside it on wide screens.
   */
  const [open, setOpen] = useState<string | null>(null);
  /** Which detail domain is on screen for the selected project. */
  const [detailTab, setDetailTab] = useState<DetailTab>("overview");
  const [threads, setThreads] = useState<Record<string, ProjectThread[]>>({});
  const [threadsLoading, setThreadsLoading] = useState<Record<string, boolean>>({});
  const [threadsErrors, setThreadsErrors] = useState<Record<string, string | null>>({});
  const [roomsByProject, setRoomsByProject] = useState<Record<string, ProjectRoomsView>>({});
  const [roomsLoading, setRoomsLoading] = useState<Record<string, boolean>>({});
  const [roomsErrors, setRoomsErrors] = useState<Record<string, string | null>>({});
  /**
   * The project being edited, or null.
   *
   * `name` travels with `instructions` because a project's name was previously
   * unchangeable from this surface — renaming meant deleting and re-creating,
   * which would strand every conversation already inside it.
   */
  const [editing, setEditing] = useState<{ id: string; name: string; instructions: string } | null>(null);
  const [editMeta, setEditMeta] = useState<{ company_id: string; folder: string }>({ company_id: "", folder: "" });
  const [botFilter, setBotFilter] = useState<string>("all");
  const [companyFilter, setCompanyFilter] = useState<string>("all");
  /** Free-text search over the project list: name or id. */
  const [query, setQuery] = useState("");
  const [membersByProject, setMembersByProject] = useState<Record<string, ProjectMember[]>>({});
  const [teamLoading, setTeamLoading] = useState<Record<string, boolean>>({});
  const [teamErrors, setTeamErrors] = useState<Record<string, string | null>>({});
  /**
   * A background re-read (the 15s poll) is in flight.
   *
   * Kept apart from `loading` on purpose: `loading` means "the surface has no
   * answer yet" and blanks the summary, while this only says the answer on
   * screen is being re-checked - the rows, their crews and the tiles stay put.
   */
  const [refreshing, setRefreshing] = useState(false);
  /** Why the last background re-read could not update a crew; cleared per cycle. */
  const [refreshError, setRefreshError] = useState<string | null>(null);
  /** One background poll at a time; a slow read must not stack cycles. */
  const backgroundLoadRef = useRef(false);
  const [selectedBots, setSelectedBots] = useState<Record<string, string[]>>({});
  const [memberRole, setMemberRole] = useState("worker");
  const [memberBusy, setMemberBusy] = useState<string | null>(null);
  const [creatingProject, setCreatingProject] = useState(false);
  // The refresh effect is installed once on mount, so it would otherwise keep
  // testing the flags from that first render. Mirror the board's interaction
  // ref: sync after commit, then test the ref inside the handlers.
  const editingRef = useRef(editing);
  useEffect(() => {
    editingRef.current = editing;
  }, [editing]);
  const creatingProjectRef = useRef(creatingProject);
  useEffect(() => {
    creatingProjectRef.current = creatingProject;
  }, [creatingProject]);
  // Quick-start: a template fills the instructions and proposes a set of agent
  // *roles*. Bots are runtime roster data, so the role→bot mapping is shown for
  // confirmation and stays editable before anything is created.
  const [templateId, setTemplateId] = useState("blank");
  const [draftInstructions, setDraftInstructions] = useState("");
  const [draftFolder, setDraftFolder] = useState("");
  /** The folder picker dialog, and which field it is choosing for. */
  const [folderPickerFor, setFolderPickerFor] = useState<"create" | "edit" | "inline" | null>(null);
  /** Folder text typed for a project that has none yet; keyed by project id. */
  const [folderDraft, setFolderDraft] = useState<Record<string, string>>({});
  /** The project whose folder is being written, or null. */
  const [folderSaving, setFolderSaving] = useState<string | null>(null);
  /** The project a direct conversation is being started for, or null. */
  const [startingConversation, setStartingConversation] = useState<string | null>(null);
  /** Files of the expanded project's bound folder, kept per project. */
  const [filesFor, setFilesFor] = useState<string | null>(null);
  const [filesByProject, setFilesByProject] = useState<Record<string, Array<{ name: string; kind: string }>>>({});
  const [filesLoading, setFilesLoading] = useState<Record<string, boolean>>({});
  const [filesErrors, setFilesErrors] = useState<Record<string, string | null>>({});
  const [draftCompanyId, setDraftCompanyId] = useState("");
  /** Every remaining field the project-create route accepts. */
  const [draftConstitution, setDraftConstitution] = useState("");
  const [draftPresentation, setDraftPresentation] = useState("");
  /** JSON parse errors are named before the request, not after a 422. */
  const [draftJsonError, setDraftJsonError] = useState<string | null>(null);
  /** Real companies for the scope picker; a failed read is disclosed. */
  const [createCompanies, setCreateCompanies] = useState<CompanySummary[]>([]);
  const [createCompaniesNote, setCreateCompaniesNote] = useState<string | null>(null);
  const [draftBots, setDraftBots] = useState<string[]>([]);
  const [touchedDraft, setTouchedDraft] = useState(false);
  /**
   * The create form's staffing/instructions/template block is collapsed by
   * default: the list used to open with every agent checkbox on screen, so the
   * first thing the Projects tab showed was a roster instead of the one field
   * needed to make a project. The gear opens it; the summary line beside the
   * gear keeps what is hidden from being invisible.
   */
  const [createSettingsOpen, setCreateSettingsOpen] = useState(true);
  /** Whether the create surface is showing at all; the page header owns the action. */
  const [createOpen, setCreateOpen] = useState(false);
  /** Search over the roster inside the create form's staffing picker. */
  const [draftBotQuery, setDraftBotQuery] = useState("");
  /** Search over the roster inside an open project's staffing card. */
  const [staffQuery, setStaffQuery] = useState("");
  /**
   * Whether an open project's "add agents" roster is showing.
   *
   * Closed by default. The roster is needed only when adding an agent (or
   * choosing the role one is added under) — the chips above already answer
   * "who is on this project", and it used to sit open under them as a wall of
   * checkboxes for everyone who is *not* on it. What hiding it cannot hide is
   * a selection already staged: that count is printed beside the button, and
   * the attach action stays available while the list is closed.
   */
  const [addAgentOpen, setAddAgentOpen] = useState(false);
  /**
   * The project whose inline section stack is expanded, and its panel.
   *
   * "View more" used to replace the whole Projects view with the inspector
   * page; the stack now lives inside the open project's own detail, so
   * expanding it never loses the project being read. The pure helpers in
   * `lib/project-hub` own the state transitions and the URL token mapping.
   */
  const [projectPanels, setProjectPanels] = useState<ProjectPanelsState>(PROJECT_PANELS_COLLAPSED);
  const inspectedProjectId = projectPanels.projectId;
  const inspectedTab = projectPanels.panel;

  /**
   * Write the expanded panel into the URL without navigating.
   *
   * `replaceState`, not a push: expanding a disclosure on one page is not a
   * new page and must not fill Back with panel changes. The project id stays
   * in the URL, so a reload still lands on the same project.
   */
  const reflectProjectPanel = useCallback((panel: InspectorTab | null) => {
    if (typeof window === "undefined") return;
    const current = `${window.location.pathname}${window.location.search}`;
    const next = projectPanelUrl(current, panel);
    if (next !== current) window.history.replaceState(null, "", next);
  }, []);

  /**
   * Expand one project's section stack, on `tab` when the caller named one.
   *
   * A deep link may name the panel in the URL instead of through a caller, so
   * an unnamed tab falls back to `?project=&panel=` when it belongs to this
   * project - that is what makes the deep link land on the section.
   */
  const resolveInspectorPanel = useCallback((projectId: string, tab?: InspectorTab): InspectorTab => {
    const fromUrl =
      typeof window === "undefined" ? PROJECT_PANELS_COLLAPSED : projectPanelsFromUrl(window.location.search);
    return tab ?? (fromUrl.projectId === projectId ? fromUrl.panel : "overview");
  }, []);

  const openInspector = useCallback(
    (projectId: string, tab?: InspectorTab) => {
      const panel = resolveInspectorPanel(projectId, tab);
      setProjectPanels((current) => selectProjectPanel(current, projectId, panel));
      setOpen(projectId);
      reflectProjectPanel(panel);
    },
    [resolveInspectorPanel, reflectProjectPanel],
  );

  /** Collapse the stack and drop the panel from the URL (the project stays). */
  const collapseInspector = () => {
    setProjectPanels((current) => ({ ...current, projectId: null }));
    reflectProjectPanel(null);
  };

  /** "View more": expand this project's stack, or collapse it when open. */
  const toggleInspector = (projectId: string) => {
    const next = toggleProjectPanels(projectPanels, projectId);
    setProjectPanels(next);
    if (next.projectId) {
      setOpen(projectId);
      reflectProjectPanel(next.panel);
    } else {
      reflectProjectPanel(null);
    }
  };
  /** "all" | "crew" | "solo" | "empty" — a view filter, never a claim about the data. */
  const [shapeFilter, setShapeFilter] = useState<"all" | "crew" | "solo" | "empty">("all");
  /**
   * Which company each project sits under, or null while that is unread.
   *
   * The link lives on the company, so this is a reverse read over every
   * company's portfolio. A failed read stays `null` — the badges then do not
   * render at all rather than claiming "no company", which is the one claim a
   * broken attribution read can never make.
   */
  const [companiesByProject, setCompaniesByProject] = useState<Map<string, ProjectCompanyRef[]> | null>(null);
  /** Companies whose own read failed, so a badge may be missing for a real reason. */
  const [companyReadFailures, setCompanyReadFailures] = useState<string[]>([]);
  /** The attribution read's own failure, kept apart from the project list. */
  const [companyIndexError, setCompanyIndexError] = useState<string | null>(null);

  const template = useMemo(() => getProjectTemplate(templateId), [templateId]);

  /**
   * The bots a template would staff, matched to its roles.
   *
   * A role is a request, not an identity: no bot is assumed to exist, and a
   * role nothing matches is simply left unstaffed rather than filled with a
   * fallback agent. The user can change every pick before creating.
   */
  const suggestBots = (roles: string[]): string[] => {
    const available = props.bots.map((b) => b.name);
    const taken = new Set<string>();
    const picked: string[] = [];
    for (const role of roles) {
      const roleHead = role.toLowerCase().split("-")[0] ?? role.toLowerCase();
      const match = available.find(
        (name) => !taken.has(name) && name.toLowerCase().includes(roleHead),
      );
      if (match) {
        taken.add(match);
        picked.push(match);
      }
    }
    return picked;
  };

  const applyTemplate = (id: string) => {
    setTemplateId(id);
    const next = getProjectTemplate(id);
    // Do not stomp on text the user already typed.
    if (!touchedDraft) setDraftInstructions(next.instructions);
    setDraftBots(suggestBots(next.roles));
  };

  const botLabel = (botName: string | null): string => {
    if (!botName) return DEFAULT_AGENT_NAME;
    return props.bots.find((b) => b.name === botName)?.display_name || botName;
  };

  /** This project's conversations, grouped per bot (multi-bot project = several groups). */
  const groupsFor = (projectId: string): Array<{ key: string; label: string; items: Thread[] }> => {
    const mine = props.threads.filter((t) => t.projectId === projectId);
    const map = new Map<string, Thread[]>();
    for (const t of mine) {
      const key = t.botName || "";
      const bucket = map.get(key);
      if (bucket) bucket.push(t);
      else map.set(key, [t]);
    }
    return Array.from(map.entries())
      .map(([key, items]) => ({
        key,
        label: botLabel(key || null),
        items: items.sort((a, b) => (b.updated_at || "").localeCompare(a.updated_at || "")),
      }))
      .sort((a, b) => b.items.length - a.items.length);
  };

  /**
   * One project's conversations as rows.
   *
   * The project's own record is the project-wide authority (it is what the
   * server returns for the project, across every bot), and the workspace
   * thread list fills in rows it has not loaded yet so a disagreement never
   * hides a conversation. The bot workspace rail is bot-scoped, so it can
   * legitimately show fewer - that is what the note above the list explains.
   */
  const conversationRowsFor = (projectId: string): ProjectConversationListRow[] => {
    const recorded = threads[projectId] || [];
    const workspace = props.threads.filter((t) => t.projectId === projectId);
    const workspaceById = new Map(workspace.map((t) => [t.thread_id, t]));
    const rows: ProjectConversationListRow[] = recorded.map((t) => ({
      threadId: t.thread_id,
      title: t.display_name || t.thread_id,
      // The project record's binding wins; workspace metadata fills it in for
      // conversations created before the projection carried a bot.
      botName: t.bot_name ?? workspaceById.get(t.thread_id)?.botName ?? null,
      messageCount: t.message_count ?? null,
      updatedAt: t.updated_at,
      recorded: true,
    }));
    const recordedIds = new Set(recorded.map((t) => t.thread_id));
    for (const t of workspace) {
      if (recordedIds.has(t.thread_id)) continue;
      rows.push({
        threadId: t.thread_id,
        title: t.title || "Untitled",
        botName: t.botName ?? null,
        messageCount: null,
        updatedAt: t.updated_at,
        recorded: false,
      });
    }
    return rows.sort((a, b) => (b.updatedAt || "").localeCompare(a.updatedAt || ""));
  };

  /**
   * Classify a project from the roster read alone.
   *
   * While the read is in flight the answer is `unknown`, not `empty` — a list
   * that has not answered must not be painted as a project with no agents. The
   * same applies to a failed read: `teamErrors` says why, and the shape badge
   * says unknown rather than quietly reporting zero.
   */
  const shapeOf = useCallback((projectId: string): ProjectShape => {
    if (teamLoading[projectId] || teamErrors[projectId]) return "unknown";
    const members = membersByProject[projectId];
    if (!members) return "unknown";
    if (members.length === 0) return "empty";
    return members.length === 1 ? "solo" : "crew";
  }, [teamLoading, teamErrors, membersByProject]);

  const visibleProjects = projects.filter((project) => {
    const needle = query.trim().toLowerCase();
    if (
      needle &&
      !project.name.toLowerCase().includes(needle) &&
      !project.id.toLowerCase().includes(needle)
    ) {
      return false;
    }
    // The shape filter narrows on what the roster reported. A project whose
    // roster is unreadable matches "all" but neither shape, so a failed read can
    // never be silently hidden by a filter the operator did not intend.
    if (shapeFilter !== "all") {
      const shape = shapeOf(project.id);
      // A read in flight is not a shape claim yet: excluding "unknown" while
      // one runs is what emptied a filtered list on every background poll. A
      // read that settled unknown (failed or never answered) is still
      // excluded, so a filter never silently hides a broken read.
      const shapePending = Boolean(teamLoading[project.id]) || refreshing;
      if (shape === "unknown") {
        if (!shapePending) return false;
      } else if (shapeFilter !== shape) {
        return false;
      }
    }
    if (companyFilter !== "all") {
      const linkedCompanies = companiesByProject?.get(project.id) || [];
      const hasCompany = Boolean(project.company_id) || linkedCompanies.length > 0;
      if (companyFilter === "personal") {
        if (hasCompany) return false;
      } else if (
        project.company_id !== companyFilter &&
        !linkedCompanies.some((c) => c.company_id === companyFilter)
      ) {
        return false;
      }
    }
    if (botFilter === "all" || teamLoading[project.id]) return true;
    const isMember = (membersByProject[project.id] || []).some((member) => member.bot_name === botFilter);
    return isMember || groupsFor(project.id).some((group) => group.key === botFilter);
  });

  const shapeCounts = useMemo(() => {
    const counts = { crew: 0, solo: 0, empty: 0, unknown: 0 };
    for (const project of projects) counts[shapeOf(project.id)] += 1;
    return counts;
  }, [projects, shapeOf]);

  /**
   * Read one project's roster.
   *
   * A background read (the poll) keeps the roster already on screen: it is a
   * re-check, not a new claim, and flipping every row to "crew unknown" while
   * it runs is the churn it used to cause. Its failure is disclosed through
   * `refreshError` without wiping the last read; a foreground read still owns
   * the per-project loading and error state.
   */
  const refreshTeam = useCallback(async (projectId: string, options?: { background?: boolean }) => {
    const background = options?.background === true;
    if (!background) {
      setTeamLoading((previous) => ({ ...previous, [projectId]: true }));
      setTeamErrors((previous) => ({ ...previous, [projectId]: null }));
    }
    try {
      const members = await listProjectAgents(projectId);
      setMembersByProject((previous) => ({ ...previous, [projectId]: members }));
      setTeamErrors((previous) => ({ ...previous, [projectId]: null }));
    } catch (err) {
      if (background) {
        setRefreshError(
          `Background refresh could not update the project crew: ${errMsg(err)}. Showing the last read.`,
        );
      } else {
        setTeamErrors((previous) => ({ ...previous, [projectId]: errMsg(err) }));
      }
    } finally {
      if (!background) setTeamLoading((previous) => ({ ...previous, [projectId]: false }));
    }
  }, []);

  const refreshThreads = useCallback(async (projectId: string) => {
    setThreadsLoading((previous) => ({ ...previous, [projectId]: true }));
    setThreadsErrors((previous) => ({ ...previous, [projectId]: null }));
    try {
      const list = await projectThreads(projectId);
      setThreads((previous) => ({ ...previous, [projectId]: list }));
    } catch (err) {
      setThreadsErrors((previous) => ({ ...previous, [projectId]: errMsg(err) }));
    } finally {
      setThreadsLoading((previous) => ({ ...previous, [projectId]: false }));
    }
  }, []);

  const refreshRooms = useCallback(async (projectId: string) => {
    setRoomsLoading((previous) => ({ ...previous, [projectId]: true }));
    setRoomsErrors((previous) => ({ ...previous, [projectId]: null }));
    try {
      const view = await projectRooms(projectId);
      setRoomsByProject((previous) => ({ ...previous, [projectId]: view }));
    } catch (err) {
      setRoomsErrors((previous) => ({ ...previous, [projectId]: errMsg(err) }));
    } finally {
      setRoomsLoading((previous) => ({ ...previous, [projectId]: false }));
    }
  }, []);

  const refreshCompanyIndex = useCallback(async () => {
    try {
      const index = await projectCompanyIndex();
      setCompaniesByProject(index.byProject);
      setCompanyReadFailures(index.unreadable);
      setCompanyIndexError(null);
    } catch (err) {
      // Stays null: no badges, and no "no company" claim either.
      setCompaniesByProject(null);
      setCompanyReadFailures([]);
      setCompanyIndexError(errMsg(err));
    }
  }, []);

  /**
   * Read the project list and every project's roster.
   *
   * `background` is the 15s poll (and the workspace-refresh event): it keeps
   * the current rows, their crews and the summary strip on screen while it
   * re-reads, because none of them became unknown just because a check
   * started. An explicit read (Refresh, a retry, a mutation) keeps the
   * original loading behaviour.
   */
  const load = useCallback(async (options?: { background?: boolean }) => {
    const background = options?.background === true;
    if (background) {
      if (backgroundLoadRef.current) return;
      backgroundLoadRef.current = true;
      setRefreshing(true);
      setRefreshError(null);
    } else {
      setLoading(true);
    }
    setError(null);
    try {
      const loaded = await listProjects();
      setProjects(loaded);
      setOpen((current) =>
        current && loaded.some((project) => project.id === current) ? current : null,
      );
      await Promise.allSettled(loaded.map((project) => refreshTeam(project.id, { background })));
    } catch (e) {
      setError(errMsg(e));
    } finally {
      if (background) {
        backgroundLoadRef.current = false;
        setRefreshing(false);
      } else {
        setLoading(false);
      }
    }
    // Attribution is a separate read with its own failure: a company that will
    // not answer must not take the project list down with it, and a list that
    // loaded must not wait on the slowest company.
    await refreshCompanyIndex();
  }, [refreshTeam, refreshCompanyIndex]);

  const refreshCreateCompanies = useCallback(async () => {
    try {
      const rows = await listCompanies();
      setCreateCompanies(rows);
      setCreateCompaniesNote(null);
    } catch (error) {
      setCreateCompaniesNote(errMsg(error));
    }
  }, []);

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await refreshCreateCompanies();
    })();
  }, [refreshCreateCompanies]);

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
    const onRefresh = () => {
      if (!editingRef.current && !creatingProjectRef.current) void load({ background: true });
    };
    window.addEventListener("phoenix:workspace-refresh", onRefresh);
    // The poll is cleared in a hidden window and catches up on show. An open
    // editor or the create sheet still suppresses the refresh either way.
    const poll = () => {
      if (!editingRef.current && !creatingProjectRef.current) {
        void load({ background: true });
      }
    };
    const stopPoll = followVisibility(
      () => window.setInterval(poll, PROJECT_REFRESH_MS),
      poll,
    );
    return () => {
      window.removeEventListener("phoenix:workspace-refresh", onRefresh);
      stopPoll();
    };
  }, [load]);

  /**
   * Open a project another surface asked for, then acknowledge it.
   *
   * The acknowledgement matters: a request left standing would re-open the
   * inspector every time this view is mounted again, so closing the drill-down
   * and visiting another tab would land the operator back in it.
   */
  const { openProjectRequest, onOpenProjectRequestHandled } = props;
  useEffect(() => {
    const request = openProjectRequest;
    if (!request) return;
    // The tab travels with the request so a caller that named one (the
    // sidebar's Knowledge row) lands on it, and everything else — "View more",
    // a company row, the board's filter — still opens on the Overview.
    void (async () => {
      openInspector(request.projectId, request.tab);
      onOpenProjectRequestHandled?.();
    })();
  }, [openProjectRequest, onOpenProjectRequestHandled, openInspector]);

  const { flash } = useNoticeTimer(setNotice, 4000);

  /**
   * Open this project's team room, creating it first when the crew has earned
   * one but none exists yet.
   *
   * The room's name is the server's to give: an existing room may have been
   * renamed or parked, so this reads `GET /groups/by-project/{id}` rather than
   * composing `project-{id}` in the client. Creation is the one case where a
   * name must be chosen, and `ensureProjectRoom` picks one deterministic key
   * so two clients cannot mint two rooms. "No room" and "the rooms could not
   * be read" are different answers and get different sentences.
   */
  const openProjectRoom = async (project: Project) => {
    if (!props.onOpenRoom) return;
    // The notice for an empty or unreadable room read renders at the top of
    // the section, so from a scrolled project detail the button looked inert.
    // Land on the Messages tab first: it renders the same answer (the empty
    // state, or the error with a Retry) beside the control that was pressed.
    setDetailTab("messages");
    try {
      // The roster is the authority on whether a shared room is earned, and
      // its handles are the room's members. Read it now rather than trusting a
      // stale panel copy.
      const members = await listProjectAgents(project.id);
      setMembersByProject((previous) => ({ ...previous, [project.id]: members }));
      // A stale roster failure would keep the project shaped "unknown" even
      // though this read just answered.
      setTeamErrors((previous) => ({ ...previous, [project.id]: null }));
      const ensured = await ensureProjectRoom({
        projectId: project.id,
        projectName: project.name,
        crew: members.map((member) => member.bot_name),
      });
      await refreshRooms(project.id);
      flash(
        ensured.created
          ? `Created ${ensured.room.name}, the shared room for ${project.name}.`
          : `Opened ${ensured.room.name}.`,
      );
      props.onOpenRoom(ensured.room.name);
    } catch (err) {
      // Re-read both halves so the panel shows the state the refusal was
      // based on (a stale roster is exactly how a "2 agents" claim goes wrong).
      await Promise.allSettled([refreshRooms(project.id), refreshTeam(project.id)]);
      flash(`The room for ${project.name} could not be opened: ${errMsg(err)}`);
    }
  };

  const toggle = async (project: Project) => {
    const isOpen = open === project.id;
    setOpen(isOpen ? null : project.id);
    if (isOpen) return;
    // The expanded section stack belongs to one project; selecting another
    // collapses it so the URL never points at a panel that is off screen.
    if (inspectedProjectId && inspectedProjectId !== project.id) collapseInspector();
    // Each project's "add agents" search starts empty: a filter typed in the
    // last project would otherwise silently narrow this one's roster to rows
    // that match, which reads as "this project has almost nobody to add".
    setStaffQuery("");
    // …and its roster starts closed: this project is being *read*, and the
    // add-agent picker belongs to the moment someone adds.
    setAddAgentOpen(false);
    await Promise.allSettled([
      refreshTeam(project.id),
      refreshThreads(project.id),
      refreshRooms(project.id),
    ]);
  };

  const act = async (fn: () => Promise<void>, ok: string): Promise<boolean> => {
    try {
      await fn();
      flash(ok);
      await load();
      return true;
    } catch (e) {
      setError(errMsg(e));
      return false;
    }
  };

  const createGlobalProject = async () => {
    const projectName = name.trim();
    if (!projectName || creatingProject) return;
    // The route accepts constitution and presentation as JSON objects. Refuse
    // malformed text here, naming the field, instead of sending a 422.
    const parseJson = (raw: string, field: string): Record<string, unknown> | null => {
      const text = raw.trim();
      if (!text) return null;
      try {
        const parsed: unknown = JSON.parse(text);
        if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
          throw new Error("must be a JSON object");
        }
        return parsed as Record<string, unknown>;
      } catch (error) {
        throw new Error(`${field}: ${error instanceof Error ? error.message : "invalid JSON"}`);
      }
    };
    try {
      setDraftJsonError(null);
      const constitution = parseJson(draftConstitution, "Constitution");
      const presentation = parseJson(draftPresentation, "Presentation");
      setCreatingProject(true);
      // Agents are sent with the project so the crew is provisioned in one
      // transaction; adding them afterwards would create a project with no
      // crew first and then patch it.
      const agents: ProjectAgentInput[] = draftBots.map((botName) => ({
        name: botName,
        role: template.roles[0] || "worker",
      }));
      const created = await createProject(projectName, draftInstructions, agents, {
        folder: draftFolder.trim() || null,
        company_id: draftCompanyId.trim() || null,
        constitution,
        presentation,
      });

      // The project and its crew are now real. A template's coordination
      // settings are a second, separate write, so apply them here and report
      // honestly if that half failed — the project itself still exists.
      if (Object.keys(template.collaboration).length > 0) {
        try {
          await updateCollaboration(created.id, template.collaboration);
        } catch (err) {
          flash(
            `Project created, but its coordination settings were not applied. ${errMsg(err)}`,
          );
          await load();
          return;
        }
      }

      setName("");
      setDraftInstructions("");
      setDraftFolder("");
      setDraftCompanyId("");
      setDraftConstitution("");
      setDraftPresentation("");
      setDraftBots([]);
      setTouchedDraft(false);
      setTemplateId("blank");
      setDraftBotQuery("");
      flash(
        agents.length > 0
          ? `Project created with ${agents.length} agent${agents.length === 1 ? "" : "s"}.`
          : "Project created.",
      );
      await load();
    } catch (err) {
      const message = errMsg(err);
      if (/^(Constitution|Presentation):/.test(message)) setDraftJsonError(message);
      else setError(message);
    } finally {
      setCreatingProject(false);
    }
  };

  const attachSelectedBots = async (projectId: string) => {
    const names = selectedBots[projectId] || [];
    if (names.length === 0 || memberBusy) return;
    setMemberBusy(projectId);
    setTeamErrors((previous) => ({ ...previous, [projectId]: null }));
    try {
      const role = memberRole.trim().slice(0, 64) || "worker";
      await attachProjectAgents(
        projectId,
        names.map((name) => ({ name, role })),
        role,
      );
      // Only claim success once the server's own roster confirms the change.
      // attachProjectAgents returning 2xx is not proof the bots joined.
      const members = await confirmProjectAgents(projectId, names, true);
      setMembersByProject((previous) => ({ ...previous, [projectId]: members }));
      setSelectedBots((previous) => ({ ...previous, [projectId]: [] }));
      flash(`${names.length} bot${names.length === 1 ? "" : "s"} added to the project.`);
    } catch (err) {
      setTeamErrors((previous) => ({ ...previous, [projectId]: errMsg(err) }));
      // Re-read the roster so the UI never keeps an unconfirmed membership.
      await refreshTeam(projectId);
    } finally {
      setMemberBusy(null);
    }
  };

  const removeBot = async (projectId: string, botName: string) => {
    if (memberBusy) return;
    setMemberBusy(projectId);
    setTeamErrors((previous) => ({ ...previous, [projectId]: null }));
    try {
      await detachProjectAgent(projectId, botName);
      const members = await confirmProjectAgents(projectId, [botName], false);
      setMembersByProject((previous) => ({ ...previous, [projectId]: members }));
      flash(`${botLabel(botName)} removed from the project.`);
    } catch (err) {
      setTeamErrors((previous) => ({ ...previous, [projectId]: errMsg(err) }));
      await refreshTeam(projectId);
    } finally {
      setMemberBusy(null);
    }
  };

  const readProjectFiles = (projectId: string, folder: string) => {
    setFilesLoading((previous) => ({ ...previous, [projectId]: true }));
    setFilesErrors((previous) => ({ ...previous, [projectId]: null }));
    listWorkspaceDir(folder)
      .then((result) => setFilesByProject((previous) => ({ ...previous, [projectId]: result.entries })))
      .catch((e) =>
        setFilesErrors((previous) => ({
          ...previous,
          [projectId]: e instanceof Error ? e.message : String(e),
        })),
      )
      .finally(() => setFilesLoading((previous) => ({ ...previous, [projectId]: false })));
  };

  const refreshSelected = async (projectId: string) => {
    await Promise.allSettled([load(), refreshThreads(projectId), refreshRooms(projectId)]);
  };

  /**
   * A project's conversation, announced in its crew room.
   *
   * The room is the shared surface the project crew reads, so a one-line
   * summary plus the thread id is how every bot on the project can find a
   * conversation. The post carries no @mention: the room route queues bot
   * turns only for explicit mentions, so sharing never spends model tokens.
   * Returns what happened, for the caller's notice.
   */
  const shareConversationWithCrew = async (
    project: Project,
    title: string,
    threadId: string,
  ): Promise<string> => {
    const room = roomsByProject[project.id]?.rooms[0];
    if (!room) return "no shared room is bound, so its crew was not notified";
    try {
      await postToRoom(
        room.name,
        "operator",
        `New project conversation “${title}” (thread ${threadId.slice(0, 8)}). Open it from ${project.name} → Work.`,
      );
      return `shared with the crew in ${room.name}`;
    } catch (error) {
      return `not shared (${errMsg(error)})`;
    }
  };

  /**
   * Start a conversation already bound to this project and open it.
   *
   * The thread is created with the project folder as its workspace - the
   * durable association - so it never passes through a chip-menu draft that
   * can flip back to "Standalone Chat". Its id is announced in the project
   * room afterwards (without an @mention, so no bot turn is queued).
   */
  const startProjectConversation = async (project: Project) => {
    const folder = projectWorkspaceFolder(project);
    if (!folder) {
      setDetailTab("overview");
      flash(
        `“${project.name}” has no project folder yet. Set one in its Overview, then start the conversation.`,
      );
      return;
    }
    if (startingConversation) return;
    setStartingConversation(project.id);
    try {
      const title = `Conversation in ${project.name}`;
      const threadId = await createThread(title, {
        botName: membersByProject[project.id]?.[0]?.bot_name ?? null,
        projectId: project.id,
        workspace: folder,
      });
      const shared = await shareConversationWithCrew(project, title, threadId);
      flash(`Started “${title}” - ${shared}.`);
      props.onThreadsChanged?.();
      props.onOpenThread(threadId);
    } catch (error) {
      setError(errMsg(error));
    } finally {
      setStartingConversation(null);
    }
  };

  /** Announce an existing conversation in the project room (explicit action). */
  const shareExistingThread = async (
    project: Project,
    thread: Pick<Thread, "thread_id" | "title">,
  ) => {
    const title = thread.title || thread.thread_id;
    const outcome = await shareConversationWithCrew(project, title, thread.thread_id);
    flash(`“${title}”: ${outcome}.`);
  };

  /**
   * Set a project folder from the inline field.
   *
   * The folder is the agent's jail, so it is validated before it is stored: a
   * path outside the configured workspace roots would be saved but never
   * usable. A missing folder inside the roots is created first.
   */
  const saveProjectFolder = async (project: Project) => {
    const folder = (folderDraft[project.id] ?? "").trim();
    if (!folder || folderSaving) return;
    setFolderSaving(project.id);
    try {
      const check = await validateWorkspacePath(folder);
      if (!check.inside_root) {
        throw new Error("That folder is outside the configured workspace roots.");
      }
      if (!check.exists) {
        if (!check.writable) throw new Error("That folder does not exist and cannot be created here.");
        await createWorkspaceDir(folder);
      } else if (!check.readable) {
        throw new Error("That folder exists but is not readable.");
      }
      await updateProject(project.id, { folder });
      setFolderDraft((previous) => {
        const next = { ...previous };
        delete next[project.id];
        return next;
      });
      flash("Project folder set.");
      await load();
    } catch (error) {
      setError(errMsg(error));
    } finally {
      setFolderSaving(null);
    }
  };

  /** One-click repair: let the server assign the project's default workspace. */
  const setDefaultProjectFolder = async (project: Project) => {
    if (folderSaving) return;
    setFolderSaving(project.id);
    try {
      const updated = await ensureProjectFolder(project.id);
      flash(`Default folder set: ${updated.folder ?? "not reported"}.`);
      await load();
    } catch (error) {
      setError(errMsg(error));
    } finally {
      setFolderSaving(null);
    }
  };

  const selectedProject = projects.find((project) => project.id === open) ?? null;

  const listUnread = Boolean(error) && projects.length === 0;
  const summary: ProjectSummary = {
    projects:
      loading && projects.length === 0
        ? null
        : listUnread
          ? null
          : projects.length,
    crew: loading || listUnread ? null : partialCount(shapeCounts.crew, shapeCounts.unknown),
    solo: loading || listUnread ? null : partialCount(shapeCounts.solo, shapeCounts.unknown),
    unknownCrew: shapeCounts.unknown,
    boardTasks: null,
    unread: listUnread,
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Projects"
          description="Every project on this installation, with its crew, work and messages in one place."
          actions={
            <>
              <button
                type="button"
                aria-expanded={createOpen}
                aria-controls="project-create"
                onClick={() => setCreateOpen((previous) => !previous)}
                className="inline-flex items-center gap-1.5 rounded-xl border border-agent-line-subtle px-3 py-2 text-xs font-semibold text-agent-ink-primary transition-colors hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
              >
                <Plus aria-hidden="true" className="size-3.5" /> New project
              </button>
              <Btn variant="ghost" onClick={() => void load()} disabled={loading || refreshing}>
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
            </>
          }
        />

        {notice && <Notice message={notice} />}
        {refreshError && <Notice message={refreshError} tone="warn" />}
        {error && projects.length > 0 && <ErrorBox message={error} onRetry={() => void load()} />}

        <ProjectSummaryStrip summary={summary} loading={loading && projects.length === 0} />

        {createOpen && (
          <div id="project-create">
            <SettingsCard title="Create project session">
              {/*
                Create is one field. Everything else a project can carry — a template,
                instructions, the staffing roster — sits behind the gear: this list
                used to open with every agent checkbox on screen, so the roster was
                the first thing on the tab when it is really the last decision. The
                line beside the gear keeps what is hidden from being invisible.
              */}
              <div className="flex items-center gap-2 flex-wrap py-3">
                <span className="min-w-40 flex-1 text-xs text-agent-ink-tertiary">
                  {createSettingsOpen
                    ? "settings open"
                    : draftBots.length > 0 || templateId !== "blank" || draftInstructions.trim()
                      ? `${draftBots.length} agent${draftBots.length === 1 ? "" : "s"} staged${
                          templateId !== "blank" ? ` · ${template.name}` : ""
                        }${draftInstructions.trim() ? " · instructions written" : ""}`
                      : "name only — nothing staged"}
                </span>
                <Btn
                  variant="ghost"
                  onClick={() => setCreateSettingsOpen((previous) => !previous)}
                  title="Template, instructions and staffing"
                >
                  <Settings2 className="size-3.5" /> Settings
                  {draftBots.length > 0 && (
                    <span className="rounded-full bg-primary text-primary-foreground text-xs px-1.5">
                      {draftBots.length}
                    </span>
                  )}
                </Btn>
              </div>

              <div className="py-3">
                <Field label="New project" hint="Example: Website redesign, Q4 planning, Customer support.">
                  <div className="flex gap-2">
                    <input
                      value={name}
                      onChange={(e) => setName(e.target.value)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") void createGlobalProject();
                      }}
                      placeholder="Project name…"
                      className={inputCls}
                      aria-label="New project name"
                    />
                    <Btn onClick={() => void createGlobalProject()} disabled={!name.trim() || creatingProject}>
                      <Plus className="size-3.5" /> {creatingProject ? "Creating…" : "Create"}
                    </Btn>
                  </div>
                </Field>
              </div>

              {!createSettingsOpen && (
                <p className="py-3 text-xs text-agent-ink-tertiary">
                  A project can be created from its name alone. Open <strong>Settings</strong> to pick a
                  template, write instructions or staff it now — agents can also be added from inside the
                  project afterwards.
                </p>
              )}

              {createSettingsOpen && (
                <div className="py-3">
                  <div className="space-y-3 rounded-xl border border-agent-line-subtle bg-agent-surface-canvas p-3">
                    <Field
                      label="Start from a template"
                      hint="A template fills the instructions and suggests which roles to staff. Nothing is created until you press Create."
                    >
                      <div className="flex gap-2">
                        <select
                          value={templateId}
                          onChange={(e) => applyTemplate(e.target.value)}
                          className={`${inputCls} !w-auto font-medium`}
                          aria-label="Project template"
                        >
                          {PROJECT_TEMPLATES.map((option) => (
                            <option key={option.id} value={option.id}>
                              {option.name} — {option.summary}
                            </option>
                          ))}
                        </select>
                        <Btn variant="ghost" onClick={() => applyTemplate(templateId)} title="Re-apply this template's suggestions">
                          <Sparkles className="size-3.5" /> Apply
                        </Btn>
                      </div>
                    </Field>

                    {template.roles.length > 0 && (
                      <p className="text-xs text-agent-ink-tertiary">
                        Looks for: {template.roles.join(", ")}.
                        {suggestBots(template.roles).length < template.roles.length && (
                          <>
                            {" "}
                            No bot matched{" "}
                            {template.roles
                              .filter((role) => {
                                const roleHead = role.toLowerCase().split("-")[0] ?? role.toLowerCase();
                                return !suggestBots(template.roles).some((bot) => bot.toLowerCase().includes(roleHead));
                              })
                              .join(", ")}{" "}
                            — create or rename a bot with that role, or pick one by hand below.
                          </>
                        )}
                      </p>
                    )}

                    {/* One project text on purpose: the Gateway stores
                        instructions and description in the same column and
                        lets a description override the instructions, so a
                        second field here would silently lose this one. */}
                    <Field
                      label="Project instructions"
                      hint="Every conversation inside this project follows these."
                    >
                      <textarea
                        value={draftInstructions}
                        onChange={(e) => {
                          setDraftInstructions(e.target.value);
                          setTouchedDraft(true);
                        }}
                        rows={2}
                        placeholder="Optional — what should the agent do in this project?"
                        className={inputCls}
                        aria-label="Project instructions"
                      />
                    </Field>

                    <div className="grid gap-2 sm:grid-cols-2">
                      <Field label="Project folder" hint="Optional local directory for project files. Left empty, the project gets a default folder under your workspace root; a folder is what lets the project hold conversations. Browse picks one inside your allowed workspace roots.">
                        <div className="flex gap-2">
                          <input
                            value={draftFolder}
                            onChange={(e) => setDraftFolder(e.target.value)}
                            placeholder="C:\work\my-project"
                            className={inputCls}
                            aria-label="Project folder"
                          />
                          <Btn variant="ghost" onClick={() => setFolderPickerFor("create")}>
                            Browse…
                          </Btn>
                        </div>
                        {folderPickerFor === "create" && (
                          <FolderPicker
                            open
                            startPath={draftFolder || null}
                            onClose={() => setFolderPickerFor(null)}
                            onPick={(path) => {
                              setDraftFolder(path);
                              setFolderPickerFor(null);
                            }}
                          />
                        )}
                      </Field>
                      <div className="space-y-1">
                        <Field
                          label="Company"
                          hint={
                            createCompaniesNote
                              ? `Company list unavailable: ${createCompaniesNote}`
                              : "Optional company scope. Leave empty for a standalone project."
                          }
                        >
                          <select
                            value={draftCompanyId}
                            onChange={(e) => setDraftCompanyId(e.target.value)}
                            className={inputCls}
                            aria-label="Company for new project"
                          >
                            <option value="">No company (standalone)</option>
                            {createCompanies.map((company) => (
                              <option key={company.company_id} value={company.company_id}>
                                {company.name || company.company_id} · {company.company_id}
                              </option>
                            ))}
                          </select>
                        </Field>
                        {createCompaniesNote && (
                          <Btn variant="ghost" onClick={() => void refreshCreateCompanies()}>
                            <RefreshCw className="size-3.5" /> Retry company list
                          </Btn>
                        )}
                      </div>
                    </div>

                    <div className="grid gap-2 sm:grid-cols-2">
                      <Field
                        label="Constitution (JSON)"
                        hint="Optional JSON object of project-level rules, sent verbatim to the runtime."
                      >
                        <textarea
                          value={draftConstitution}
                          onChange={(e) => {
                            setDraftConstitution(e.target.value);
                            setDraftJsonError(null);
                          }}
                          rows={3}
                          placeholder={'{"rules": []}'}
                          className={`${inputCls} font-mono`}
                          aria-label="Project constitution JSON"
                        />
                      </Field>
                      <Field
                        label="Presentation (JSON)"
                        hint="Optional JSON object describing how the project presents itself."
                      >
                        <textarea
                          value={draftPresentation}
                          onChange={(e) => {
                            setDraftPresentation(e.target.value);
                            setDraftJsonError(null);
                          }}
                          rows={3}
                          placeholder={'{"theme": "dark"}'}
                          className={`${inputCls} font-mono`}
                          aria-label="Project presentation JSON"
                        />
                      </Field>
                    </div>
                    {draftJsonError && <ErrorBox message={draftJsonError} />}

                    {props.bots.length > 0 && (
                      <div className="space-y-1">
                        <span className="text-xs font-semibold">
                          Staff this project{draftBots.length > 0 ? ` (${draftBots.length} selected)` : ""}
                        </span>
                        <span className="block text-xs font-normal text-agent-ink-tertiary">
                          Two or more agents get a shared group room. One agent works solo.
                        </span>
                        <div className="mb-1.5 flex flex-wrap items-center gap-1.5">
                          <input
                            value={draftBotQuery}
                            onChange={(e) => setDraftBotQuery(e.target.value)}
                            placeholder="Search agents by name or handle…"
                            className={`${inputCls} !w-auto min-w-40 flex-1`}
                            aria-label="Search agents to staff"
                          />
                          <Btn
                            variant="ghost"
                            onClick={() =>
                              setDraftBots((previous) =>
                                Array.from(new Set([...previous, ...staffRows(props.bots, draftBotQuery, previous).map((bot) => bot.name)])),
                              )
                            }
                            disabled={staffRows(props.bots, draftBotQuery, draftBots).length === 0}
                            title="Stage every agent this search currently shows"
                          >
                            <CheckCheck className="size-3.5" /> Select shown
                          </Btn>
                          <Btn variant="ghost" onClick={() => setDraftBots([])} disabled={draftBots.length === 0}>
                            <X className="size-3.5" /> Clear
                          </Btn>
                        </div>
                        <div className="grid gap-1.5 sm:grid-cols-2">
                          {staffRows(props.bots, draftBotQuery, draftBots).map((bot) => {
                            const checked = draftBots.includes(bot.name);
                            return (
                              <label
                                key={bot.name}
                                aria-label={`${bot.display_name || bot.name} @${bot.name}`}
                                className="flex cursor-pointer items-center gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2.5 py-2 hover:border-agent-line-strong"
                              >
                                <input
                                  type="checkbox"
                                  checked={checked}
                                  onChange={(event) =>
                                    setDraftBots((previous) =>
                                      event.target.checked
                                        ? [...previous, bot.name]
                                        : previous.filter((botName) => botName !== bot.name),
                                    )
                                  }
                                  className="accent-primary"
                                />
                                <span className="min-w-0">
                                  <span className="block truncate text-xs font-medium">{bot.display_name || bot.name}</span>
                                  <span className="block truncate font-mono text-xs text-agent-ink-tertiary">@{bot.name}</span>
                                </span>
                              </label>
                            );
                          })}
                        </div>
                        {staffRows(props.bots, draftBotQuery, draftBots).length === 0 && (
                          <p className="text-xs text-agent-ink-tertiary">
                            No agent matches “{draftBotQuery.trim()}” — the roster reported{" "}
                            {props.bots.length} agent{props.bots.length === 1 ? "" : "s"} in total.
                          </p>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              )}
            </SettingsCard>
          </div>
        )}

        <MasterDetail
          listLabel="Projects"
          listWidth={360}
          list={
            <div className="flex flex-col gap-2">
              <section aria-label="Find a project" className="space-y-2">
                <h2 className="text-xs font-semibold text-agent-ink-primary">Find a project</h2>
                <label className="block">
                  <span className="sr-only">Search projects</span>
                  <input
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    placeholder="Search projects by name or id…"
                    className={inputCls}
                    aria-label="Search projects"
                  />
                </label>

                {/*
                  Two filters, both honest about what they hide. The shape counts are
                  counted from real roster reads; a project whose roster could not be
                  read is counted as unknown rather than folded into "single agent".
                */}
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-xs font-semibold">Crew type:</span>
                  {(["all", "crew", "solo", "empty"] as const).map((option) => (
                    <button
                      key={option}
                      type="button"
                      onClick={() => setShapeFilter(option)}
                      aria-pressed={shapeFilter === option}
                      className={`rounded-full border px-2.5 py-0.5 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus ${
                        shapeFilter === option
                          ? "border-agent-line-strong bg-agent-surface-raised text-agent-ink-primary"
                          : "border-agent-line-subtle bg-agent-surface-card text-agent-ink-secondary hover:text-agent-ink-primary"
                      }`}
                    >
                      {option === "all"
                        ? `All (${projects.length})`
                        : option === "crew"
                          ? `Team crews (${shapeCounts.crew})`
                          : option === "solo"
                            ? `Single agent (${shapeCounts.solo})`
                            : `Unstaffed (${shapeCounts.empty})`}
                    </button>
                  ))}
                  {shapeCounts.unknown > 0 && (
                    <span className="text-xs text-agent-status-attention">
                      {shapeCounts.unknown} project{shapeCounts.unknown === 1 ? "" : "s"}: crew not reported
                    </span>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  <label className="text-xs font-semibold" htmlFor="project-company-filter">
                    Scope:
                  </label>
                  <select
                    id="project-company-filter"
                    value={companyFilter}
                    onChange={(e) => setCompanyFilter(e.target.value)}
                    className={`${inputCls} !w-auto`}
                    aria-label="Filter projects by scope"
                  >
                    <option value="all">All scopes</option>
                    <option value="personal">Personal (no company)</option>
                    {Array.from(
                      new Map([
                        ...Array.from(companiesByProject?.values() ?? [])
                          .flat()
                          .map((c) => [c.company_id, c.name || c.company_id] as const),
                        ...projects.flatMap((p) =>
                          p.company_id ? ([[p.company_id, p.company_id]] as const) : [],
                        ),
                      ]).entries(),
                    ).map(([cid, cname]) => (
                      <option key={cid} value={cid}>
                        Company: {cname}
                      </option>
                    ))}
                  </select>
                  <label className="text-xs font-semibold" htmlFor="project-bot-filter">
                    Agent:
                  </label>
                  <select
                    id="project-bot-filter"
                    value={botFilter}
                    onChange={(e) => setBotFilter(e.target.value)}
                    className={`${inputCls} !w-auto font-medium`}
                  >
                    <option value="all">All bots</option>
                    {props.bots.map((b) => (
                      <option key={b.name} value={b.name}>
                        {b.display_name}
                      </option>
                    ))}
                  </select>
                </div>
              </section>

              {botFilter !== "all" && (
                <span className="text-xs text-agent-ink-tertiary">
                  {visibleProjects.length} project{visibleProjects.length === 1 ? "" : "s"} involve {botLabel(botFilter)}
                </span>
              )}

              {botFilter === "all" && companyReadFailures.length > 0 ? (
                <span className="text-xs text-agent-ink-tertiary">
                  {companyReadFailures.length} company read{companyReadFailures.length === 1 ? "" : "s"} failed, so a
                  project may sit under a company that was not listed.
                </span>
              ) : null}
              {companyIndexError && !selectedProject ? (
                <UnavailableNotice
                  what="company attribution"
                  reason={companyIndexError}
                  onRetry={() => void refreshCompanyIndex()}
                />
              ) : null}

              {projects.length === 0 ? (
                error ? (
                  <UnavailableNotice what="the project list" reason={error} onRetry={() => void load()} />
                ) : loading ? (
                  <LoadingRows what="the project list" rows={4} />
                ) : (
                  <EmptyState
                    title="No projects yet"
                    hint="Create one above, then move conversations into it from the chat sidebar."
                  />
                )
              ) : visibleProjects.length === 0 ? (
                <EmptyState
                  title="No projects match this filter"
                  hint="Clear the search or pick another crew type, scope or bot."
                />
              ) : (
                <ul className="space-y-2">
                  {visibleProjects.map((p) => {
                    const total = conversationRowsFor(p.id).length;
                    const members = membersByProject[p.id] ?? [];
                    const membersKnown =
                      membersByProject[p.id] !== undefined && !teamLoading[p.id] && !teamErrors[p.id];
                    const shapeMeta = SHAPE_META[shapeOf(p.id)];
                    const firstCompany = companiesByProject?.get(p.id)?.[0];
                    const companyLabel =
                      firstCompany?.name || firstCompany?.company_id || p.company_id || null;
                    const selected = open === p.id;
                    return (
                      <li key={p.id}>
                        <button
                          type="button"
                          onClick={() => void toggle(p)}
                          aria-current={selected ? "true" : undefined}
                          className={`w-full rounded-xl border p-3 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus ${
                            selected
                              ? "border-agent-line-strong bg-agent-surface-raised"
                              : "border-agent-line-subtle bg-agent-surface-card hover:bg-agent-surface-raised"
                          }`}
                        >
                          <span className="flex items-start justify-between gap-2">
                            <span className="min-w-0 flex-1">
                              <span className="flex flex-wrap items-center gap-1.5">
                                <span className="truncate text-sm font-semibold text-agent-ink-primary">{p.name}</span>
                                {/* The id is what every other API call needs, and it was
                                    previously unreachable from the UI. */}
                                <span
                                  className="inline-flex items-center gap-0.5 font-mono text-xs text-agent-ink-tertiary"
                                  title={`Project id: ${p.id}`}
                                >
                                  <Hash className="size-2.5" />
                                  <span>{p.id.slice(0, 8)}</span>
                                </span>
                                <Badge tone={shapeMeta.tone} title={shapeMeta.title}>
                                  {shapeMeta.label}
                                </Badge>
                                {companyLabel ? (
                                  <span className="inline-flex items-center gap-0.5 rounded-full bg-agent-surface-raised px-1.5 py-0.5 text-xs font-medium text-agent-ink-secondary">
                                    <Building2 className="size-2.5" /> {companyLabel}
                                  </span>
                                ) : companiesByProject === null ? (
                                  <span className="text-xs text-agent-ink-tertiary">company not reported</span>
                                ) : null}
                              </span>
                              <span className="mt-0.5 line-clamp-2 block text-xs text-agent-ink-secondary">
                                {p.instructions || "No instructions yet."}
                              </span>
                            </span>
                            <span className="flex shrink-0 items-center gap-1.5">
                              <span
                                aria-hidden="true"
                                className={`size-2 rounded-full ${projectStatusDotClass(p.status)}`}
                              />
                              <span className="text-xs text-agent-ink-tertiary">{projectStatusText(p.status)}</span>
                            </span>
                          </span>
                          <span className="mt-1.5 flex flex-wrap items-center gap-1">
                            <span
                              className="inline-flex items-center gap-0.5 rounded-full bg-agent-surface-raised px-1.5 py-0.5 text-xs font-medium text-agent-ink-secondary"
                              title={`${total} conversation${total === 1 ? "" : "s"} in this project`}
                            >
                              <MessagesSquare className="size-2.5" />
                              <span>{total} chat{total === 1 ? "" : "s"}</span>
                            </span>
                            <span
                              className="inline-flex items-center gap-0.5 rounded-full bg-agent-surface-raised px-1.5 py-0.5 text-xs font-medium text-agent-ink-secondary"
                              title={membersKnown ? `${members.length} bot${members.length === 1 ? "" : "s"} attached` : "The project team has not been read"}
                            >
                              <Users className="size-2.5" />
                              <span>
                                {membersKnown ? (
                                  <>{members.length} bot{members.length === 1 ? "" : "s"}</>
                                ) : (
                                  "not reported"
                                )}
                              </span>
                            </span>
                            {p.folder ? (
                              <span
                                className="inline-flex max-w-[220px] items-center gap-0.5 truncate rounded-full bg-agent-surface-raised px-1.5 py-0.5 font-mono text-xs text-agent-ink-secondary"
                                title={`Folder: ${p.folder}`}
                              >
                                <Folder className="size-2.5 shrink-0" />
                                <span className="truncate">{p.folder}</span>
                              </span>
                            ) : null}
                            {p.updated_at ? (
                              <span className="text-xs text-agent-ink-tertiary" title={p.updated_at}>
                                updated {absoluteStamp(p.updated_at) ?? "not reported"}
                              </span>
                            ) : null}
                          </span>
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          }
          empty={
            <EmptyState
              title="Select a project"
              hint="Pick a project on the left to read its crew, work and messages."
            />
          }
          detail={
            selectedProject ? (
              <div className="space-y-3" data-slot="project-detail">
                {projects
                  .filter((p) => p.id === open)
                  .map((p) => {
                    const conversationRows = conversationRowsFor(p.id);
                    const total = conversationRows.length;
                    const members = membersByProject[p.id] ?? [];
                    // An unread roster is not an empty one: undefined, loading
                    // and errored all mean "not reported", never zero.
                    const membersKnown =
                      membersByProject[p.id] !== undefined &&
                      !teamLoading[p.id] &&
                      !teamErrors[p.id];
                    const firstMember = members[0];
                    const teamError = teamErrors[p.id];
                    const selectedCount = (selectedBots[p.id] || []).length;
                    const shapeMeta = SHAPE_META[shapeOf(p.id)];
                    const indexedCompanies = companiesByProject?.get(p.id) ?? [];
                    const firstCompany = companiesByProject?.get(p.id)?.[0];
                    // Every company the index knows, plus the project's own
                    // company_id when the reverse read did not list it: a second
                    // company must stay reachable, not just the first.
                    const companyTargets = Array.from(
                      new Map([
                        ...indexedCompanies.map(
                          (company) => [company.company_id, company.name || company.company_id] as const,
                        ),
                        ...(p.company_id ? ([[p.company_id, p.company_id]] as const) : []),
                      ]).entries(),
                    ).map(([company_id, name]) => ({ company_id, name }));
                    const companyLabel =
                      firstCompany?.name || firstCompany?.company_id || p.company_id || null;
                    const addable = staffRows(
                      props.bots.filter((bot) => !members.some((member) => member.bot_name === bot.name)),
                      staffQuery,
                      selectedBots[p.id] || [],
                    );
                    const threadRows = threads[p.id];
                    const threadError = threadsErrors[p.id];
                    const threadLoading = Boolean(threadsLoading[p.id]);
                    const roomsView = roomsByProject[p.id];
                    const roomError = roomsErrors[p.id];
                    const roomLoading = Boolean(roomsLoading[p.id]);
                    const room = roomsView?.rooms[0];
                    const recentThreads = [...(threadRows ?? [])]
                      .sort((a, b) => (b.updated_at || "").localeCompare(a.updated_at || ""))
                      .slice(0, 3);
                    const presentationCount = Object.keys(p.presentation).length;
                    const fileEntries = filesByProject[p.id] ?? [];
                    const fileError = filesErrors[p.id];
                    const fileLoading = Boolean(filesLoading[p.id]);
                    const companyNote = companyIndexError
                      ? "company attribution unavailable"
                      : companiesByProject === null
                        ? "company not reported"
                        : "No company";
                    const relationItems: ProjectRelation[] = [
                      {
                        key: "project",
                        label: "Project",
                        value: p.id.length <= 20 ? p.id : p.id.slice(0, 8),
                        href: projectViewUrl(p.id),
                        note: "This project's own deep link.",
                      },
                      {
                        key: "board",
                        label: "Board",
                        value: "tasks",
                        href: boardViewUrl(p.id),
                        note: "Open this project's board.",
                      },
                      room
                        ? {
                            key: "room",
                            label: "Room",
                            value: room.name,
                            href: roomViewUrl(room.name),
                            note: "Open this project's room.",
                          }
                        : {
                            key: "room",
                            label: "Room",
                            value: roomLoading ? "reading…" : roomError ? "unreadable" : "no room yet",
                            note: roomError ?? "A shared room opens once two agents are on the project; Room creates it.",
                          },
                      ...companyTargets.map((company) => ({
                        key: `company-${company.company_id}`,
                        label: "Company",
                        value: company.name,
                        href: companyViewUrl(company.company_id),
                        note: `Open ${company.name} in Companies.`,
                      })),
                      ...(companyTargets.length === 0
                        ? [
                            {
                              key: "company",
                              label: "Company",
                              value: "not linked",
                              note: companyNote,
                            },
                          ]
                        : []),
                      !membersKnown
                        ? {
                            key: "agents",
                            label: "Agents",
                            value: teamLoading[p.id] ? "reading…" : "not reported",
                            note: teamError ?? "The project team has not been read.",
                          }
                        : firstMember
                          ? {
                              key: "agents",
                              label: "Agents",
                              value: firstMember.bot_name,
                              href: botDetailUrl(firstMember.bot_name),
                              note: "Open the first agent's page.",
                            }
                          : {
                              key: "agents",
                              label: "Agents",
                              value: "none yet",
                              note: "No agents are attached to this project.",
                            },
                    ];
                    const detailTabItems = DETAIL_TABS.map((entry) => ({
                      ...entry,
                      count:
                        entry.id === "crew" && membersKnown
                          ? members.length
                          : entry.id === "work" && threadRows
                            ? threadRows.length
                            : entry.id === "messages" && roomsView
                              ? roomsView.rooms.length
                              : null,
                    }));
                    return (
                      <div key={p.id} className="space-y-3">
                        <ProjectDetailHeader
                          name={p.name}
                          projectId={p.id}
                          shapeLabel={shapeMeta.label}
                          shapeTitle={shapeMeta.title}
                          shapeTone={shapeMeta.tone}
                          status={p.status}
                          companyLabel={companyLabel}
                          companyNote={companyNote}
                          actions={
                            <>
                              <Btn
                                variant="ghost"
                                className="lg:hidden"
                                onClick={() => setOpen(null)}
                                title="Back to the project list"
                              >
                                <ArrowLeft className="size-3.5" /> Back to projects
                              </Btn>
                              <Btn
                                variant="ghost"
                                onClick={() => void startProjectConversation(p)}
                                disabled={startingConversation === p.id}
                                title="Create a new conversation already bound to this project and open it"
                              >
                                <MessageSquarePlus className="size-3.5" />{" "}
                                {startingConversation === p.id ? "Starting…" : "Start conversation"}
                              </Btn>
                              <Btn
                                variant="ghost"
                                onClick={() => props.onOpenProjectBoard?.(p.id)}
                                disabled={!props.onOpenProjectBoard}
                                title="Open this project's board in the Kanban view"
                              >
                                <LayoutGrid className="size-3.5" /> Board
                              </Btn>
                              <Btn
                                variant="ghost"
                                onClick={() => void openProjectRoom(p)}
                                disabled={!props.onOpenRoom}
                                title="Open this project's team room in the Messages view, creating it when the crew has earned one"
                              >
                                <MessagesSquare className="size-3.5" /> Room
                              </Btn>
                              {props.onOpenCompany && firstCompany ? (
                                <Btn
                                  variant="ghost"
                                  onClick={() => props.onOpenCompany?.(firstCompany.company_id)}
                                  title={`Open ${firstCompany.name || firstCompany.company_id} in Companies`}
                                >
                                  <Building2 className="size-3.5" /> Company
                                </Btn>
                              ) : props.onOpenCompany && p.company_id ? (
                                <Btn
                                  variant="ghost"
                                  onClick={() => {
                                    const companyId = p.company_id;
                                    if (companyId) props.onOpenCompany?.(companyId);
                                  }}
                                  title={`Open ${p.company_id} in Companies`}
                                >
                                  <Building2 className="size-3.5" /> Company
                                </Btn>
                              ) : null}
                              <Btn
                                variant="ghost"
                                onClick={() => void refreshSelected(p.id)}
                                disabled={Boolean(
                                  teamLoading[p.id] || threadsLoading[p.id] || roomsLoading[p.id],
                                )}
                                title="Re-read this project's crew, conversations and rooms"
                              >
                                <RefreshCw className="size-3.5" /> Refresh
                              </Btn>
                              <Btn
                                variant="danger"
                                onClick={() =>
                                  setConfirm({
                                    title: `Delete project "${p.name}"?`,
                                    description: "Chats inside are kept.",
                                    confirmLabel: "Delete project",
                                    destructive: true,
                                    run: () => act(() => deleteProject(p.id), "Deleted."),
                                  })
                                }
                              >
                                <Trash2 className="size-3.5" /> Delete
                              </Btn>
                            </>
                          }
                        />

                        <ProjectRelationRow items={relationItems} />

                        {companyIndexError ? (
                          <UnavailableNotice
                            what="company attribution"
                            reason={companyIndexError}
                            onRetry={() => void refreshCompanyIndex()}
                          />
                        ) : null}

                        <fieldset className="m-0 min-w-0 border-0 p-0 flex flex-wrap items-center gap-1.5" aria-label={`Deep reads for ${p.name}`}>
                          <Btn
                            variant="ghost"
                            aria-expanded={inspectedProjectId === p.id}
                            onClick={() => toggleInspector(p.id)}
                            title={`Read every detail of ${p.name} inline`}
                          >
                            <Sparkles className="size-3.5" /> {inspectedProjectId === p.id ? "View less" : "View more"}
                          </Btn>
                          <Btn variant="ghost" onClick={() => openInspector(p.id, "memory")} title={`Open ${p.name}'s shared memory in the hub`}>
                            <Brain className="size-3.5" /> Memory
                          </Btn>
                          <Btn variant="ghost" onClick={() => openInspector(p.id, "conversations")} title={`Open the conversations belonging to ${p.name} in the hub`}>
                            <MessageSquareText className="size-3.5" /> Conversations
                          </Btn>
                          <span className="text-xs text-agent-ink-tertiary">
                            Skills and crew are on the hub&apos;s Overview.
                          </span>
                        </fieldset>

                        {open === p.id && (
                          <>
                            <PageTabs
                              aria-label="Project detail sections"
                              variant="segmented"
                              items={detailTabItems}
                              value={detailTab}
                              onChange={(id) => {
                                const next = DETAIL_TABS.find((entry) => entry.id === id);
                                if (next) setDetailTab(next.id);
                              }}
                            />
                            <DetailPanel tab="overview" active={detailTab}>
                            <ProjectCard title="Overview" icon={<Folder className="size-4 text-agent-ink-secondary" />}>
                              <dl className="space-y-0">
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Name</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{p.name}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Project id</dt>
                                  <dd className="min-w-0 break-all text-right font-mono text-xs font-medium text-agent-ink-primary">{p.id}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Status</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{projectStatusText(p.status)}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Company</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{companyLabel ?? companyNote}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Folder</dt>
                                  <dd className="min-w-0 break-all text-right font-mono text-xs font-medium text-agent-ink-primary">{p.folder ?? "not reported"}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Created</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{absoluteStamp(p.created_at) ?? "not reported"}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Updated</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{absoluteStamp(p.updated_at) ?? "not reported"}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Conversations</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{total} chat{total === 1 ? "" : "s"}</dd>
                                </div>
                              </dl>
                              {!p.folder && (
                                <div className="space-y-2 rounded-xl border border-agent-status-attention/40 bg-agent-status-attention/5 p-2.5">
                                  <p className="text-xs font-semibold text-agent-status-attention">No project folder</p>
                                  <p className="text-xs text-agent-ink-secondary">
                                    A conversation is bound to a project through its folder: the folder is the
                                    project workspace and the agent&apos;s filesystem jail. Without one, chats cannot
                                    be scoped to this project.
                                  </p>
                                  <div className="flex flex-wrap gap-2">
                                    <input
                                      value={folderDraft[p.id] ?? ""}
                                      onChange={(event) =>
                                        setFolderDraft((previous) => ({ ...previous, [p.id]: event.target.value }))
                                      }
                                      placeholder="Path inside your workspace roots…"
                                      className={`${inputCls} min-w-52 flex-1`}
                                      aria-label={`Project folder for ${p.name}`}
                                    />
                                    <Btn variant="ghost" onClick={() => setFolderPickerFor("inline")}>
                                      Browse…
                                    </Btn>
                                    <Btn
                                      onClick={() => void saveProjectFolder(p)}
                                      disabled={!(folderDraft[p.id] ?? "").trim() || folderSaving === p.id}
                                    >
                                      {folderSaving === p.id ? "Saving…" : "Set folder"}
                                    </Btn>
                                    <Btn
                                      variant="ghost"
                                      onClick={() => void setDefaultProjectFolder(p)}
                                      disabled={folderSaving === p.id}
                                      title="Create the default folder under your workspace root"
                                    >
                                      Use default
                                    </Btn>
                                  </div>
                                  {folderPickerFor === "inline" && (
                                    <FolderPicker
                                      open
                                      startPath={(folderDraft[p.id] ?? "").trim() || null}
                                      onClose={() => setFolderPickerFor(null)}
                                      onPick={(path) => {
                                        setFolderDraft((previous) => ({ ...previous, [p.id]: path }));
                                        setFolderPickerFor(null);
                                      }}
                                    />
                                  )}
                                </div>
                              )}
                              <div className="space-y-1">
                                <p className="text-xs font-semibold text-agent-ink-secondary">Instructions</p>
                                <p className="whitespace-pre-wrap text-xs text-agent-ink-primary">{p.instructions || "No instructions yet."}</p>
                              </div>
                              {presentationCount > 0 ? (
                                <details className="rounded-xl border border-agent-line-subtle p-2.5">
                                  <summary className="cursor-pointer text-xs font-semibold text-agent-ink-secondary">
                                    Presentation ({presentationCount} field{presentationCount === 1 ? "" : "s"})
                                  </summary>
                                  <dl className="mt-2 space-y-1">
                                    {presentationRows(p.presentation).map((row) => (
                                      <div key={row.label} className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1 last:border-0">
                                        <dt className="shrink-0 font-mono text-xs text-agent-ink-tertiary">{row.label}</dt>
                                        <dd className="min-w-0 break-words text-right text-xs font-medium text-agent-ink-primary">{row.value}</dd>
                                      </div>
                                    ))}
                                  </dl>
                                </details>
                              ) : null}
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="crew" active={detailTab}>
                            <ProjectCard title="Crew" icon={<Users className="size-4 text-agent-ink-secondary" />}>
                              <p className="text-xs text-agent-ink-secondary">
                                Attach the agents this project works with. Two or more open a shared room.
                              </p>
                              <div className="flex flex-wrap items-center justify-between gap-2">
                                <p className="inline-flex items-center gap-1.5 text-xs font-semibold text-agent-ink-primary">
                                  <Users className="size-3.5 text-agent-ink-secondary" /> Staff &amp; agents{" "}
                                  {teamLoading[p.id] ? "(loading…)" : membersKnown ? `(${members.length})` : "(not reported)"}
                                </p>
                                <Btn variant="ghost" onClick={() => void refreshTeam(p.id)} disabled={teamLoading[p.id]}>
                                  <RefreshCw className="size-3.5" /> {teamLoading[p.id] ? "Loading…" : "Refresh team"}
                                </Btn>
                              </div>

                              {teamError ? (
                                <UnavailableNotice
                                  what="the project team"
                                  reason={teamError}
                                  onRetry={() => void refreshTeam(p.id)}
                                  retrying={Boolean(teamLoading[p.id])}
                                />
                              ) : null}

                              {teamLoading[p.id] ? (
                                <LoadingRows what="the project team" rows={2} />
                              ) : !membersKnown ? (
                                <p className="text-xs text-agent-ink-secondary">
                                  The project team is not reported
                                  {teamError ? " — the reason is above." : "."}
                                </p>
                              ) : members.length === 0 ? (
                                <p className="text-xs text-agent-ink-secondary">
                                  No agents are attached yet — open <strong>Add agent</strong> to pick some.
                                </p>
                              ) : (
                                <ul className="flex flex-wrap gap-1.5">
                                  {members.map((member) => (
                                    <li
                                      key={member.bot_name}
                                      className="inline-flex items-center gap-1.5 rounded-lg border border-agent-line-subtle bg-agent-surface-canvas px-2 py-1 text-xs"
                                    >
                                      {/*
                                        A staff chip is a project UI, so picking an agent
                                        here has to reach that agent's full record. The name
                                        is the link; the remove control stays a separate
                                        target so the two can never be confused.
                                      */}
                                      <span
                                        aria-hidden="true"
                                        className="inline-flex size-5 shrink-0 items-center justify-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary"
                                      >
                                        {initials(botLabel(member.bot_name))}
                                      </span>
                                      <Link
                                        href={`/bots/${encodeURIComponent(member.bot_name)}`}
                                        className="font-semibold hover:text-agent-ink-primary hover:underline"
                                        title={`Open ${botLabel(member.bot_name)}'s full profile: soul, capabilities, skills, model and performance`}
                                      >
                                        {botLabel(member.bot_name)}
                                      </Link>
                                      <span className="text-agent-ink-tertiary">{member.role_in_project}</span>
                                      <Badge tone={member.status === "active" ? "green" : "gray"}>{member.status}</Badge>
                                      <button
                                        type="button"
                                        onClick={() => void removeBot(p.id, member.bot_name)}
                                        disabled={Boolean(memberBusy)}
                                        className="text-agent-ink-tertiary hover:text-agent-status-error disabled:opacity-40"
                                        title={`Remove ${botLabel(member.bot_name)} from this project`}
                                        aria-label={`Remove ${botLabel(member.bot_name)} from this project`}
                                      >
                                        <X className="size-3" />
                                      </button>
                                    </li>
                                  ))}
                                </ul>
                              )}

                              {props.bots.length > 0 && (
                                <div className="space-y-2 border-t border-agent-line-subtle pt-3">
                                  {/*
                                    The roster shows only where it is needed: adding an
                                    agent, or choosing the role one is added under. The
                                    chips above already answer "who is on this project";
                                    this is every agent who is NOT on it, and it sat open
                                    under them by default. The line beside the button keeps
                                    a staged selection from vanishing with the list it was
                                    staged from.
                                  */}
                                  <div className="flex flex-wrap items-center gap-2">
                                    <Btn
                                      variant="ghost"
                                      onClick={() => setAddAgentOpen((previous) => !previous)}
                                      title={
                                        addAgentOpen
                                          ? "Hide the agent roster"
                                          : "Show the agent roster to add someone to this project"
                                      }
                                    >
                                      {addAgentOpen ? <X className="size-3.5" /> : <UserPlus className="size-3.5" />}
                                      {addAgentOpen ? "Hide roster" : "Add agent"}
                                    </Btn>
                                    {selectedCount > 0 && (
                                      <span className="text-xs text-agent-ink-tertiary">
                                        {selectedCount} staged, not added yet
                                      </span>
                                    )}
                                    {!addAgentOpen && selectedCount > 0 && (
                                      <Btn onClick={() => void attachSelectedBots(p.id)} disabled={memberBusy === p.id}>
                                        <UserPlus className="size-3.5" /> Add {selectedCount} selected bot{selectedCount === 1 ? "" : "s"}
                                      </Btn>
                                    )}
                                  </div>

                                  {addAgentOpen && (
                                    <div className="space-y-2">
                                      <div className="flex flex-wrap items-center gap-2">
                                        <label className="text-xs font-semibold text-agent-ink-secondary" htmlFor={`role-${p.id}`}>
                                          New bot role
                                        </label>
                                        <input
                                          id={`role-${p.id}`}
                                          value={memberRole}
                                          onChange={(event) => setMemberRole(event.target.value)}
                                          maxLength={64}
                                          className="min-w-32 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2 py-1 text-xs text-agent-ink-primary"
                                          placeholder="worker"
                                        />
                                      </div>
                                      <div className="flex flex-wrap items-center gap-1.5">
                                        <input
                                          value={staffQuery}
                                          onChange={(event) => setStaffQuery(event.target.value)}
                                          placeholder="Search agents not on this project…"
                                          className={`${inputCls} !w-auto min-w-40 flex-1`}
                                          aria-label={`Search agents to add to ${p.name}`}
                                        />
                                        <Btn
                                          variant="ghost"
                                          onClick={() =>
                                            setSelectedBots((previous) => ({
                                              ...previous,
                                              [p.id]: Array.from(new Set([...(previous[p.id] || []), ...addable.map((bot) => bot.name)])),
                                            }))
                                          }
                                          disabled={addable.length === 0}
                                          title="Stage every agent this search currently shows"
                                        >
                                          <CheckCheck className="size-3.5" /> Select shown
                                        </Btn>
                                        <Btn
                                          variant="ghost"
                                          onClick={() => setSelectedBots((previous) => ({ ...previous, [p.id]: [] }))}
                                          disabled={selectedCount === 0}
                                        >
                                          <X className="size-3.5" /> Clear
                                        </Btn>
                                      </div>
                                      <div className="grid gap-1.5 sm:grid-cols-2">
                                        {addable.map((bot) => {
                                          const checked = (selectedBots[p.id] || []).includes(bot.name);
                                          return (
                                            <label key={bot.name} aria-label={`${bot.display_name || bot.name} @${bot.name}`} className="flex cursor-pointer items-center gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2.5 py-2 hover:border-agent-line-strong">
                                              <input
                                                type="checkbox"
                                                checked={checked}
                                                onChange={(event) =>
                                                  setSelectedBots((previous) => {
                                                    const current = previous[p.id] || [];
                                                    return {
                                                      ...previous,
                                                      [p.id]: event.target.checked
                                                        ? [...current, bot.name]
                                                        : current.filter((name) => name !== bot.name),
                                                    };
                                                  })
                                                }
                                                className="accent-primary"
                                              />
                                              <span className="min-w-0">
                                                <span className="block truncate text-xs font-medium">{bot.display_name || bot.name}</span>
                                                <span className="block truncate font-mono text-xs text-agent-ink-tertiary">@{bot.name}</span>
                                              </span>
                                            </label>
                                          );
                                        })}
                                      </div>
                                      {addable.length === 0 && (
                                        <p className="text-xs text-agent-ink-tertiary">
                                          {staffQuery.trim()
                                            ? `No agent outside this project matches “${staffQuery.trim()}”.`
                                            : "Every agent on the roster is already on this project."}
                                        </p>
                                      )}
                                      <Btn
                                        onClick={() => void attachSelectedBots(p.id)}
                                        disabled={memberBusy === p.id || selectedCount === 0}
                                      >
                                        <UserPlus className="size-3.5" /> {selectedCount > 0 ? `Add ${selectedCount} selected bot${selectedCount === 1 ? "" : "s"}` : "Select bots to add"}
                                      </Btn>
                                    </div>
                                  )}
                                </div>
                              )}
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="details" active={detailTab}>
                            <ProjectCard title="Project details" icon={<Pencil className="size-4 text-agent-ink-secondary" />}>
                              <div className="flex flex-wrap items-center justify-between gap-2">
                                <p className="text-xs text-agent-ink-secondary">
                                  Rename, retarget or rewrite what every conversation in this project follows.
                                </p>
                                {editing?.id !== p.id && (
                                  <Btn
                                    variant="ghost"
                                    onClick={() => {
                                      setEditing({ id: p.id, name: p.name, instructions: p.instructions });
                                      setEditMeta({ company_id: p.company_id ?? "", folder: p.folder ?? "" });
                                    }}
                                  >
                                    <Pencil className="size-3.5" /> Edit
                                  </Btn>
                                )}
                              </div>
                              {editing?.id === p.id ? (
                                <div className="space-y-2">
                                  <Field label="Project name" hint="Shown everywhere this project is listed.">
                                    <input
                                      value={editing.name}
                                      onChange={(e) => setEditing({ ...editing, name: e.target.value })}
                                      className={inputCls}
                                      aria-label="Project name"
                                    />
                                  </Field>
                                  <Field label="Project instructions" hint="The agent follows these in every conversation inside this project.">
                                    <textarea
                                      value={editing.instructions}
                                      onChange={(e) => setEditing({ ...editing, instructions: e.target.value })}
                                      rows={3}
                                      className={inputCls}
                                      aria-label="Project instructions to save"
                                    />
                                  </Field>
                                  <div className="grid gap-2 sm:grid-cols-2">
                                    <Field label="Project folder" hint="Optional local directory. Browse picks one inside your allowed workspace roots.">
                                      <div className="flex gap-2">
                                        <input
                                          value={editMeta.folder}
                                          onChange={(e) => setEditMeta({ ...editMeta, folder: e.target.value })}
                                          className={inputCls}
                                          placeholder="C:\work\my-project"
                                          aria-label="Project folder"
                                        />
                                        <Btn variant="ghost" onClick={() => setFolderPickerFor("edit")}>
                                          Browse…
                                        </Btn>
                                      </div>
                                      {folderPickerFor === "edit" && (
                                        <FolderPicker
                                          open
                                          startPath={editMeta.folder || null}
                                          onClose={() => setFolderPickerFor(null)}
                                          onPick={(path) => {
                                            setEditMeta({ ...editMeta, folder: path });
                                            setFolderPickerFor(null);
                                          }}
                                        />
                                      )}
                                    </Field>
                                    <Field label="Company ID" hint="Optional company scope.">
                                      <input
                                        value={editMeta.company_id}
                                        onChange={(e) => setEditMeta({ ...editMeta, company_id: e.target.value })}
                                        className={inputCls}
                                        placeholder="northwind-robotics"
                                        aria-label="Company ID"
                                      />
                                    </Field>
                                  </div>
                                  <div className="flex gap-2">
                                    <Btn
                                      onClick={() =>
                                        void act(
                                          () =>
                                            updateProject(p.id, {
                                              name: editing.name.trim() || p.name,
                                              instructions: editing.instructions,
                                              folder: editMeta.folder.trim() || null,
                                              company_id: editMeta.company_id.trim() || null,
                                            }).then(() => setEditing(null)),
                                          "Project updated.",
                                        )
                                      }
                                      disabled={!editing.name.trim() || (editing.name === p.name && editing.instructions === p.instructions && editMeta.folder === (p.folder ?? "") && editMeta.company_id === (p.company_id ?? ""))}
                                    >
                                      Save changes
                                    </Btn>
                                    <Btn variant="ghost" onClick={() => setEditing(null)}>Cancel</Btn>
                                  </div>
                                </div>
                              ) : (
                                <div className="space-y-1.5">
                                  <p className="text-xs font-semibold text-agent-ink-primary">{p.name}</p>
                                  <p className="whitespace-pre-wrap text-xs text-agent-ink-secondary">{p.instructions || "No instructions yet."}</p>
                                </div>
                              )}
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="work" active={detailTab}>
                            <ProjectCard
                              title="Work"
                              icon={<LayoutGrid className="size-4 text-agent-ink-secondary" />}
                              actions={
                                <Link
                                  href={boardViewUrl(p.id)}
                                  className="inline-flex items-center gap-1 rounded-lg border border-agent-line-subtle px-2 py-1 text-xs font-semibold text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
                                >
                                  Open board <ChevronRight aria-hidden="true" className="size-3" />
                                </Link>
                              }
                            >
                              <p className="text-xs text-agent-ink-tertiary">{PROJECT_CONVERSATION_SCOPE_NOTE}</p>
                              <StateBoundary
                                loading={threadLoading}
                                error={threadError ? `This project's conversations could not be read: ${threadError}` : null}
                                onRetry={() => void refreshThreads(p.id)}
                                skeleton={<LoadingRows what="this project's conversations" rows={2} />}
                              >
                                {conversationRows.length === 0 ? (
                                  <p className="text-xs text-agent-ink-secondary">
                                    Empty — Start conversation above, or move a chat here from the sidebar menu.
                                  </p>
                                ) : (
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
                                )}
                              </StateBoundary>
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="messages" active={detailTab}>
                            <ProjectCard
                              title="Messages"
                              icon={<MessagesSquare className="size-4 text-agent-ink-secondary" />}
                              actions={
                                room ? (
                                  <Link
                                    href={roomViewUrl(room.name)}
                                    className="inline-flex items-center gap-1 rounded-lg border border-agent-line-subtle px-2 py-1 text-xs font-semibold text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
                                  >
                                    Open room <ChevronRight aria-hidden="true" className="size-3" />
                                  </Link>
                                ) : (
                                  <Btn variant="ghost" onClick={() => void openProjectRoom(p)} disabled={!props.onOpenRoom}>
                                    <MessagesSquare className="size-3.5" /> Find room
                                  </Btn>
                                )
                              }
                            >
                              <StateBoundary
                                loading={roomLoading}
                                error={roomError ? `This project's rooms could not be read: ${roomError}` : null}
                                onRetry={() => void refreshRooms(p.id)}
                                skeleton={<LoadingRows what="this project's rooms" rows={1} />}
                                empty={!roomsView || roomsView.rooms.length === 0}
                                emptyState={
                                  <p className="text-xs text-agent-ink-secondary">
                                    {membersKnown && members.length >= 2
                                      ? "No room is bound to this project yet. Find room creates one for the crew."
                                      : membersKnown
                                        ? `No room yet — a shared room opens once this project has 2 agents. It has ${members.length}.`
                                        : "No room is bound to this project. The crew roster has not been read, so whether one is due is unknown."}
                                  </p>
                                }
                              >
                                <ul className="space-y-1">
                                  {(roomsView?.rooms ?? []).map((row) => (
                                    <li
                                      key={row.name}
                                      className="flex flex-wrap items-center gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-canvas px-2.5 py-1.5 text-xs"
                                    >
                                      <span className="font-medium text-agent-ink-primary">{row.name}</span>
                                      <Badge tone={row.status === "active" ? "green" : "gray"}>{row.status}</Badge>
                                      <span className="text-agent-ink-tertiary">
                                        {row.memberCount} member{row.memberCount === 1 ? "" : "s"}
                                      </span>
                                      <Link
                                        href={roomViewUrl(row.name)}
                                        className="ml-auto font-semibold text-agent-ink-primary hover:underline"
                                      >
                                        Open
                                      </Link>
                                    </li>
                                  ))}
                                </ul>
                              </StateBoundary>
                              <div className="space-y-1 border-t border-agent-line-subtle pt-2">
                                <p className="text-xs font-semibold text-agent-ink-secondary">Recent activity</p>
                                <StateBoundary
                                  loading={threadLoading}
                                  error={threadError ? `Recent activity could not be read: ${threadError}` : null}
                                  empty={recentThreads.length === 0}
                                  emptyState={
                                    <p className="text-xs text-agent-ink-tertiary">No recent activity reported.</p>
                                  }
                                  skeleton={<LoadingRows what="recent activity" rows={1} />}
                                >
                                  <ul className="space-y-0.5">
                                    {recentThreads.map((t) => (
                                      <li key={t.thread_id} className="flex items-center justify-between gap-2 text-xs">
                                        <button
                                          type="button"
                                          onClick={() => props.onOpenThread(t.thread_id)}
                                          className="truncate text-left text-agent-ink-secondary hover:text-agent-ink-primary"
                                        >
                                          {t.display_name || t.thread_id}
                                        </button>
                                        <span className="shrink-0 text-agent-ink-tertiary">
                                          {relTime(t.updated_at) ?? "no date"}
                                        </span>
                                      </li>
                                    ))}
                                  </ul>
                                </StateBoundary>
                              </div>
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="operations" active={detailTab}>
                            <SettingsCard title="Project controls">
                              <SettingsRow
                                label="Project lifecycle"
                                description={
                                  p.status === "archived"
                                    ? "This project is archived; restoring returns it to the active list."
                                    : "Archiving keeps its conversations and takes it out of the active list."
                                }
                              >
                                {p.status === "archived" ? (
                                  <Btn variant="ghost" onClick={() => void act(() => restoreProject(p.id), "Restored.")}>
                                    <ArchiveRestore className="size-3.5" /> Restore
                                  </Btn>
                                ) : (
                                  <Btn variant="ghost" onClick={() => void act(() => archiveProject(p.id), "Archived.")}>
                                    <Archive className="size-3.5" /> Archive
                                  </Btn>
                                )}
                              </SettingsRow>
                              {p.folder && (
                                <SettingsRow label="Project files" description={p.folder}>
                                  <Btn
                                    variant="ghost"
                                    onClick={() => {
                                      const folder = p.folder;
                                      if (!folder) return;
                                      if (filesFor === p.id) {
                                        setFilesFor(null);
                                        return;
                                      }
                                      setFilesFor(p.id);
                                      readProjectFiles(p.id, folder);
                                    }}
                                  >
                                    <Folder className="size-3.5" /> Files{filesFor === p.id ? " (open)" : ""}
                                  </Btn>
                                </SettingsRow>
                              )}
                              {filesFor === p.id && (
                                <div className="space-y-1 rounded-xl border border-agent-line-subtle bg-agent-surface-canvas p-2.5 my-3">
                                  <p className="break-all text-xs text-agent-ink-tertiary">{p.folder}</p>
                                  {fileLoading ? (
                                    <LoadingRows what="the project folder" rows={1} />
                                  ) : fileError ? (
                                    <div className="flex flex-wrap items-center gap-2">
                                      <p className="text-xs text-agent-status-error" role="alert">{fileError}</p>
                                      <Btn
                                        variant="ghost"
                                        onClick={() => {
                                          const folder = p.folder;
                                          if (folder) readProjectFiles(p.id, folder);
                                        }}
                                      >
                                        <RefreshCw className="size-3.5" /> Retry
                                      </Btn>
                                    </div>
                                  ) : fileEntries.length === 0 ? (
                                    <p className="text-xs text-agent-ink-tertiary">
                                      The folder is empty — the agent&apos;s work products will appear here.
                                    </p>
                                  ) : (
                                    <ul className="space-y-0.5">
                                      {fileEntries.map((entry) => (
                                        <li key={entry.name} className="flex items-center gap-2 text-xs">
                                          {entry.kind === "dir" ? (
                                            <Folder aria-hidden="true" className="size-3 text-agent-ink-tertiary" />
                                          ) : (
                                            <FileText aria-hidden="true" className="size-3 text-agent-ink-tertiary" />
                                          )}
                                          <span className="truncate">{entry.name}</span>
                                        </li>
                                      ))}
                                    </ul>
                                  )}
                                </div>
                              )}
                            </SettingsCard>

                            <ProjectCard title="Live project state" icon={<Brain className="size-4 text-agent-ink-secondary" />}>
                              <ProjectOverviewPanel projectId={p.id} onOpenLive={props.onOpenLiveProject} />
                              <ProjectCrewPanel
                                projectId={p.id}
                                projectName={p.name}
                                onAddAgent={() => {
                                  setDetailTab("crew");
                                  setAddAgentOpen(true);
                                }}
                              />
                            </ProjectCard>
                            </DetailPanel>

                            {inspectedProjectId === p.id && (
                              <ProjectInspectorSection
                                projectId={p.id}
                                initialTab={inspectedTab}
                                onTabChange={(next) => {
                                  setProjectPanels((current) => selectProjectPanel(current, p.id, next));
                                  reflectProjectPanel(next);
                                }}
                                onOpenThread={props.onOpenThread}
                                onClose={collapseInspector}
                                onOpenLiveProject={props.onOpenLiveProject}
                                onOpenRoom={props.onOpenRoom}
                                onOpenProjectBoard={props.onOpenProjectBoard}
                                onOpenCompany={props.onOpenCompany}
                              />
                            )}
                          </>
                        )}
                      </div>
                    );
                  })}
              </div>
            ) : null
          }
        />
      </div>

      <ConfirmDialog
        open={confirm !== null}
        onCancel={() => setConfirm(null)}
        onConfirm={async () => {
          const pending = confirm;
          if (!pending) return;
          await pending.run();
          setConfirm(null);
        }}
        title={confirm?.title ?? ""}
        {...(confirm?.description === undefined ? {} : { description: confirm.description })}
        confirmLabel={confirm?.confirmLabel ?? "Confirm"}
        destructive={confirm?.destructive ?? false}
      />
    </div>
  );
}
