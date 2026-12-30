import { type ReactNode, useCallback, useEffect, useId, useMemo, useState } from "react";
import { Link } from "react-router-dom";

import { CompanyDirectoryCard } from "../../components/common/CompanyDirectoryCard";
import {
  PageTabs,
  pageTabIds,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "../../components/patterns";
import { Button } from "../../components/primitives/Button";
import { EmptyState, ErrorBox, Field, inputCls } from "../../components/ui";
import { workspaceCompanyEntry } from "../../lib/company-directory";
import { followVisibility } from "../../lib/visibility";
import {
  type Bot,
  type CompanyAnalytics,
  type CompanyRoom,
  type CompanySummary,
  type CompanyWorkspaceNavigationRequest,
  type CompanyWorkspaceOpenRequest,
  type CompanyWorkspaceTab,
  createWorkspaceApi,
  type WorkspaceApi,
  type WorkspaceView,
} from "../../lib/workspace-api";

type Tab = CompanyWorkspaceTab;

/** One completed company read, applied together so its panels never split. */
interface CompanyLoad {
  view: WorkspaceView;
  analytics: CompanyAnalytics;
  board: WorkspaceView["board"];
  room: CompanyRoom | null;
}

const TABS: { id: Tab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "bots", label: "Bots" },
  { id: "projects", label: "Projects" },
  { id: "board", label: "Board" },
  { id: "rooms", label: "Messages" },
];

function companyRoomTitle(
  roomName: string,
  category: string | null | undefined,
  bots: readonly Bot[],
  address = roomName,
): string {
  if (category !== "direct") return `#${roomName}`;
  const directTarget = address.replace(/^direct-/, "");
  const matchedBot = bots.find(
    (bot) =>
      bot.id === directTarget ||
      bot.profile_id === directTarget ||
      directTarget.endsWith(`-${bot.id}`) ||
      bot.name.toLowerCase() === directTarget.toLowerCase(),
  );
  return `Direct · ${matchedBot ? matchedBot.name : directTarget}`;
}

/**
 * One tab panel.
 *
 * The strip and its panels share one id base through `pageTabIds`, so each tab
 * controls a panel that actually exists and each panel is named by its tab.
 * Inactive panels stay mounted and `hidden`, so a draft, an open room or a
 * filtered board survives a tab switch.
 */
function WorkspaceTabPanel({
  id,
  active,
  baseId,
  children,
}: {
  id: Tab;
  active: Tab;
  baseId: string;
  children: ReactNode;
}) {
  const ids = pageTabIds(baseId, id);
  return (
    <div
      role="tabpanel"
      id={ids.panel}
      aria-labelledby={ids.tab}
      hidden={active !== id}
      className="min-w-0 space-y-3"
    >
      {children}
    </div>
  );
}

/** A titled block inside a tab: the workspace's third level of hierarchy. */
function WorkspaceCard({
  title,
  description,
  children,
}: {
  title: string;
  description?: string;
  children: ReactNode;
}) {
  return (
    <section
      aria-label={title}
      className="space-y-3 rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4"
    >
      <div className="min-w-0">
        <h3 className="text-sm font-semibold text-agent-ink-primary">{title}</h3>
        {description ? (
          <p className="mt-0.5 text-xs text-agent-ink-secondary">{description}</p>
        ) : null}
      </div>
      {children}
    </section>
  );
}

/** A labelled figure; `value` is whatever the server measured, never invented. */
function Metric({ label, value }: { label: string; value: ReactNode }) {
  return (
    <div className="rounded-xl border border-agent-line-subtle bg-agent-surface-card px-3 py-2.5">
      <div className="text-xs text-agent-ink-tertiary">{label}</div>
      <div className="mt-0.5 text-sm font-semibold text-agent-ink-primary">{value}</div>
    </div>
  );
}

/** A thin measured bar; the caller decides the tone from the reading. */
function Meter({ percent, attention = false }: { percent: number; attention?: boolean }) {
  const clamped = Math.max(0, Math.min(100, percent));
  return (
    <div className="h-1.5 overflow-hidden rounded-full bg-agent-surface-raised">
      <div
        className="h-full"
        style={{
          width: `${clamped}%`,
          background: attention ? "hsl(var(--agent-status-error))" : "hsl(var(--agent-accent-1))",
        }}
      />
    </div>
  );
}

export function CompanyWorkspacePanel({
  api,
  openCompanyRequest,
  onOpenCompanyRequestHandled,
  onNavigate,
  onCompaniesLoaded,
}: {
  api?: WorkspaceApi;
  openCompanyRequest?: CompanyWorkspaceOpenRequest | null | undefined;
  onOpenCompanyRequestHandled?: (() => void) | undefined;
  onNavigate?: ((request: CompanyWorkspaceNavigationRequest) => void) | undefined;
  /** Reports this registry's own count so the parent can pick a populated directory. */
  onCompaniesLoaded?: (count: number) => void;
}) {
  const client = useMemo(() => api ?? createWorkspaceApi(), [api]);
  const [companies, setCompanies] = useState<CompanySummary[]>([]);
  const [companiesLoaded, setCompaniesLoaded] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [view, setView] = useState<WorkspaceView | null>(null);
  const [board, setBoard] = useState<WorkspaceView["board"] | null>(null);
  const [boardProject, setBoardProject] = useState("");
  const [analytics, setAnalytics] = useState<CompanyAnalytics | null>(null);
  const [room, setRoom] = useState<CompanyRoom | null>(null);
  const [draft, setDraft] = useState("");
  const [companyName, setCompanyName] = useState("");
  const [creating, setCreating] = useState(false);
  const [blueprint, setBlueprint] = useState("software_agency");
  const [tagline, setTagline] = useState("");
  const [projectName, setProjectName] = useState("");
  const [cardTitle, setCardTitle] = useState("");
  const [tab, setTab] = useState<Tab>("overview");
  // One id base for the strip and its panels, so every aria-controls resolves.
  const tabsBaseId = useId();
  // Each independent read keeps its own reason: a failed board filter must not
  // render as an empty board, and a failed registry read must not render as
  // "No companies yet".
  const [listError, setListError] = useState<string | null>(null);
  const [viewError, setViewError] = useState<string | null>(null);
  const [boardError, setBoardError] = useState<string | null>(null);
  const [roomError, setRoomError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Company edit/delete. Renaming writes through PUT, deleting takes a second
  // click to confirm because a deleted company cannot come back.
  const [editingCompany, setEditingCompany] = useState(false);
  const [editCompanyName, setEditCompanyName] = useState("");
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  // A request is an event: its nonce is acknowledged once, so a re-render (or a
  // new handler identity) cannot re-open the same company. The key is state
  // because the request is resolved during render (see below).
  const [handledRequestKey, setHandledRequestKey] = useState<string | null>(null);
  const [pendingOpen, setPendingOpen] = useState<{
    company: string;
    request: CompanyWorkspaceOpenRequest;
  } | null>(null);

  // The registry's one read, shared by the manual refresh and the mount effect.
  const readCompanies = useCallback(() => client.listCompanies(), [client]);

  const refresh = useCallback(async () => {
    setBusy(true);
    try {
      const rows = await readCompanies();
      setCompanies(rows);
      onCompaniesLoaded?.(rows.length);
      setListError(null);
      return rows;
    } catch (failure) {
      setListError(failure instanceof Error ? failure.message : "Could not load companies.");
      return [];
    } finally {
      setBusy(false);
      setCompaniesLoaded(true);
    }
  }, [readCompanies, onCompaniesLoaded]);

  useEffect(() => {
    let live = true;
    readCompanies().then(
      (rows) => {
        if (!live) return;
        setCompanies(rows);
        onCompaniesLoaded?.(rows.length);
        setListError(null);
        setCompaniesLoaded(true);
      },
      (failure: unknown) => {
        if (!live) return;
        setListError(failure instanceof Error ? failure.message : "Could not load companies.");
        setCompaniesLoaded(true);
      },
    );
    return () => {
      live = false;
    };
  }, [readCompanies, onCompaniesLoaded]);

  // The synchronous half of opening a company: the selection and everything
  // derived from the previous one.
  const beginOpen = useCallback((company: string, request?: CompanyWorkspaceOpenRequest) => {
    setSelected(company);
    setTab(request?.tab ?? "overview");
    setView(null);
    setBoard(null);
    setBoardProject(request?.projectId ?? "");
    setAnalytics(null);
    setRoom(null);
    setListError(null);
    setViewError(null);
    setBoardError(null);
    setRoomError(null);
    setActionError(null);
    setBusy(true);
    setEditingCompany(false);
    setConfirmingDelete(false);
    setEditCompanyName("");
  }, []);

  // The read half: no state of its own, so a caller can await it first and apply
  // the answer afterwards.
  const readCompany = useCallback(
    async (company: string, request?: CompanyWorkspaceOpenRequest): Promise<CompanyLoad> => {
      const [view, analytics, boardRead, room] = await Promise.all([
        client.workspace(company),
        client.analytics(company),
        request?.tab === "board" ? client.board(company, request.projectId) : Promise.resolve(null),
        request?.tab === "rooms" && request.roomName
          ? client.readRoom(company, request.roomName)
          : Promise.resolve(null),
      ]);
      return { view, analytics, board: boardRead?.board ?? view.board, room };
    },
    [client],
  );

  // The answer, applied in one place: the server's read replaces the
  // placeholders the synchronous half left behind.
  const landCompany = useCallback((load: CompanyLoad) => {
    setView(load.view);
    setBoard(load.board);
    setAnalytics(load.analytics);
    setRoom(load.room);
    setViewError(null);
  }, []);

  const open = useCallback(
    async (company: string, request?: CompanyWorkspaceOpenRequest) => {
      beginOpen(company, request);
      try {
        landCompany(await readCompany(company, request));
      } catch (failure) {
        setViewError(
          failure instanceof Error ? failure.message : "Could not load the company workspace.",
        );
      } finally {
        setBusy(false);
      }
    },
    [beginOpen, landCompany, readCompany],
  );

  // A request from another surface opens exactly one company, once. It is
  // resolved during render (React's derived-state pattern, as CompanySection
  // does): the selection is synchronous, and the reads follow in the effect
  // below.
  const request = openCompanyRequest;
  const requestKey = request ? `${request.nonce}:${request.companyId}` : null;
  if (request && requestKey && companiesLoaded && handledRequestKey !== requestKey) {
    const match = companies.find((company) => company.id === request.companyId);
    if (match) {
      setHandledRequestKey(requestKey);
      setPendingOpen({ company: match.slug, request });
      beginOpen(match.slug, request);
    }
    // A core Company OS id won't match a plugin id. Do NOT acknowledge the
    // request here - the parent CompanySection owns that case and opens it
    // from the core list.
  }

  useEffect(() => {
    if (handledRequestKey === null) return;
    onOpenCompanyRequestHandled?.();
  }, [handledRequestKey, onOpenCompanyRequestHandled]);

  // The request's reads run from the promise callbacks, so the effect itself
  // never sets state synchronously.
  useEffect(() => {
    if (!pendingOpen) return;
    const pending = pendingOpen;
    void readCompany(pending.company, pending.request)
      .then((load) => {
        landCompany(load);
      })
      .catch((failure: unknown) => {
        setViewError(
          failure instanceof Error ? failure.message : "Could not load the company workspace.",
        );
      })
      .finally(() => {
        setBusy(false);
        setPendingOpen(null);
      });
  }, [pendingOpen, readCompany, landCompany]);

  useEffect(() => {
    const syncSelected = async () => {
      void refresh();
      if (!selected) return;
      try {
        const [nextView, nextAnalytics] = await Promise.all([
          client.workspace(selected),
          client.analytics(selected),
        ]);
        setView(nextView);
        setAnalytics(nextAnalytics);
        if (tab === "board") {
          const nextBoard = await client.board(selected, boardProject || undefined);
          setBoard(nextBoard.board);
        }
      } catch {
        // A background refresh keeps the current view; the explicit reads above
        // report their own failures.
      }
    };
    const onRefresh = () => {
      void syncSelected();
    };
    window.addEventListener("phoenix:workspace-refresh", onRefresh);
    // The 15s board sync follows the window: paused while hidden (nothing can
    // be read there), with one immediate sync on show before the cadence
    // resumes.
    const stopSyncing = followVisibility(
      () => window.setInterval(() => void syncSelected(), 15_000),
      () => void syncSelected(),
    );
    return () => {
      window.removeEventListener("phoenix:workspace-refresh", onRefresh);
      stopSyncing();
    };
  }, [refresh, client, selected, tab, boardProject]);

  const createCompany = useCallback(async () => {
    if (!companyName.trim()) {
      setActionError("Enter a company name.");
      return;
    }
    setBusy(true);
    try {
      const result = await client.createCompany({
        name: companyName.trim(),
        blueprint,
        ...(tagline.trim() ? { tagline: tagline.trim() } : {}),
      });
      setCompanyName("");
      setTagline("");
      const rows = await refresh();
      const created = rows.find((company) => company.slug === result.company.slug);
      if (!created)
        setActionError("Company was created, but it was not returned by the refreshed list.");
      else setCreating(false);
    } catch (failure) {
      setActionError(failure instanceof Error ? failure.message : "Could not create the company.");
    } finally {
      setBusy(false);
    }
  }, [blueprint, client, companyName, refresh, tagline]);

  const renameCompany = useCallback(async () => {
    if (!selected) return;
    if (!editCompanyName.trim()) {
      setActionError("Enter a company name.");
      return;
    }
    setBusy(true);
    try {
      await client.updateCompany(selected, { name: editCompanyName.trim() });
      setEditingCompany(false);
      await refresh();
      // The open view still shows the old name until it is re-read.
      try {
        setView(await client.workspace(selected));
      } catch {
        // Background refresh will retry.
      }
      window.dispatchEvent(new CustomEvent("phoenix:workspace-refresh"));
    } catch (failure) {
      setActionError(failure instanceof Error ? failure.message : "Could not rename the company.");
    } finally {
      setBusy(false);
    }
  }, [client, editCompanyName, refresh, selected]);

  const removeCompany = useCallback(async () => {
    if (!selected) return;
    setBusy(true);
    try {
      await client.deleteCompany(selected);
      setConfirmingDelete(false);
      setSelected(null);
      setView(null);
      setRoom(null);
      await refresh();
      window.dispatchEvent(new CustomEvent("phoenix:workspace-refresh"));
    } catch (failure) {
      setActionError(failure instanceof Error ? failure.message : "Could not delete the company.");
      setConfirmingDelete(false);
    } finally {
      setBusy(false);
    }
  }, [client, refresh, selected]);

  const openRoom = useCallback(
    async (name: string) => {
      if (!selected) return;
      setRoomError(null);
      try {
        setRoom(await client.readRoom(selected, name));
      } catch (failure) {
        setRoomError(failure instanceof Error ? failure.message : "Could not read the room.");
      }
    },
    [client, selected],
  );

  const openDirect = useCallback(
    async (bot: Bot) => {
      if (!selected) return;
      setBusy(true);
      setRoomError(null);
      try {
        setRoom(await client.directRoom(selected, bot.id));
        const nextView = await client.workspace(selected);
        setView(nextView);
        setBoard(nextView.board);
        setBoardProject("");
        setTab("rooms");
        setActionError(null);
      } catch (failure) {
        setRoomError(
          failure instanceof Error ? failure.message : "Could not open the direct chat.",
        );
      } finally {
        setBusy(false);
      }
    },
    [client, selected],
  );

  const createProject = useCallback(async () => {
    if (!selected || !projectName.trim()) return;
    setBusy(true);
    try {
      await client.createProject(selected, { name: projectName.trim() });
      setProjectName("");
      const nextView = await client.workspace(selected);
      setView(nextView);
      setBoard(nextView.board);
      setActionError(null);
    } catch (failure) {
      setActionError(failure instanceof Error ? failure.message : "Could not create the project.");
    } finally {
      setBusy(false);
    }
  }, [client, projectName, selected]);

  const createCard = useCallback(async () => {
    if (!selected || !cardTitle.trim()) return;
    setBusy(true);
    try {
      await client.createCard(selected, {
        title: cardTitle.trim(),
        ...(boardProject ? { project_id: boardProject } : {}),
      });
      setCardTitle("");
      const [nextView, nextAnalytics] = await Promise.all([
        client.workspace(selected),
        client.analytics(selected),
      ]);
      const nextBoard = await client.board(selected, boardProject || undefined);
      setView(nextView);
      setBoard(nextBoard.board);
      setAnalytics(nextAnalytics);
      setActionError(null);
    } catch (failure) {
      setActionError(
        failure instanceof Error ? failure.message : "Could not create the kanban card.",
      );
    } finally {
      setBusy(false);
    }
  }, [boardProject, cardTitle, client, selected]);

  const openProjectBoard = useCallback(
    async (projectId: string) => {
      if (!selected) return;
      setBusy(true);
      setBoardError(null);
      try {
        const result = await client.board(selected, projectId);
        setBoard(result.board);
        setBoardProject(projectId);
        setTab("board");
      } catch (failure) {
        setBoardError(
          failure instanceof Error ? failure.message : "Could not open the project board.",
        );
      } finally {
        setBusy(false);
      }
    },
    [client, selected],
  );

  const filterBoard = useCallback(
    async (projectId: string) => {
      if (!selected) return;
      setBusy(true);
      setBoardError(null);
      try {
        const result = await client.board(selected, projectId || undefined);
        setBoard(result.board);
        setBoardProject(projectId);
      } catch (failure) {
        setBoardError(
          failure instanceof Error ? failure.message : "Could not filter the company board.",
        );
      } finally {
        setBusy(false);
      }
    },
    [client, selected],
  );

  const navigateToWorkspace = (
    destination: "projects" | "kanban" | "messages",
    targetTab: Tab,
    options?: { projectId?: string; roomName?: string },
  ) => {
    if (!view) return;
    if (onNavigate) {
      onNavigate({ companyId: view.company.company_id, destination, tab: targetTab, ...options });
      return;
    }
    setTab(targetTab);
    if (targetTab === "board" && options?.projectId) void filterBoard(options.projectId);
    if (targetTab === "rooms" && options?.roomName) void openRoom(options.roomName);
  };

  const send = useCallback(async () => {
    if (!selected || !room || draft.trim().length === 0) return;
    try {
      await client.postMessage(selected, room.room.name, draft.trim());
      setDraft("");
      await openRoom(room.room.name);
    } catch (failure) {
      setActionError(failure instanceof Error ? failure.message : "Could not post the message.");
    }
  }, [client, draft, openRoom, room, selected]);

  const move = useCallback(
    async (cardId: string, status: string) => {
      if (!selected) return;
      try {
        await client.moveCard(selected, cardId, status);
        const nextView = await client.workspace(selected);
        setView(nextView);
        setBoard((await client.board(selected, boardProject || undefined)).board);
        setAnalytics(await client.analytics(selected));
      } catch (failure) {
        setActionError(failure instanceof Error ? failure.message : "Could not move the card.");
      }
    },
    [boardProject, client, selected],
  );

  const nextColumn = (status: string): string | null => {
    const columns = view?.board.columns ?? [];
    const index = columns.findIndex((column) => column.id === status);
    if (index < 0 || index + 1 >= columns.length) return null;
    return columns[index + 1]?.id ?? null;
  };

  const closeCompany = () => {
    setSelected(null);
    setView(null);
    setRoom(null);
    setViewError(null);
    setBoardError(null);
    setRoomError(null);
    setActionError(null);
    setEditingCompany(false);
    setConfirmingDelete(false);
  };

  if (!selected) {
    return (
      <section aria-label="Company workspaces" className="min-w-0 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-agent-ink-primary">Your companies</h2>
            <p className="mt-0.5 text-xs text-agent-ink-secondary">
              Choose a company to open its complete workspace and details.
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button variant="secondary" size="sm" onClick={() => void refresh()} disabled={busy}>
              Refresh
            </Button>
            <Button
              variant={creating ? "ghost" : "primary"}
              size="sm"
              onClick={() => setCreating((value) => !value)}
              disabled={busy}
            >
              {creating ? "Cancel" : "+ Create new company"}
            </Button>
          </div>
        </div>

        {creating ? (
          <SettingsCard
            title="Create a company"
            description="A name and a blueprint provision the workspace, its bots, projects, board and rooms."
          >
            <form
              onSubmit={(event) => {
                event.preventDefault();
                void createCompany();
              }}
              className="space-y-3 py-3"
            >
              <div className="grid gap-3 sm:grid-cols-2">
                <Field label="Company name">
                  <input
                    aria-label="Company name"
                    value={companyName}
                    onChange={(event) => setCompanyName(event.target.value)}
                    placeholder="Company name"
                    className={inputCls}
                  />
                </Field>
                <Field label="Blueprint">
                  <select
                    aria-label="Company blueprint"
                    value={blueprint}
                    onChange={(event) => setBlueprint(event.target.value)}
                    className={inputCls}
                  >
                    <option value="software_agency">Software agency</option>
                    <option value="design_studio">Design studio</option>
                    <option value="research_lab">Research lab</option>
                  </select>
                </Field>
                <Field label="Tagline" hint="Optional.">
                  <input
                    aria-label="Company tagline"
                    value={tagline}
                    onChange={(event) => setTagline(event.target.value)}
                    placeholder="Tagline (optional)"
                    className={inputCls}
                  />
                </Field>
              </div>
              <Button type="submit" size="sm" disabled={busy || !companyName.trim()}>
                {busy ? "Creating…" : "Create company"}
              </Button>
            </form>
          </SettingsCard>
        ) : null}

        <StateBoundary
          loading={!companiesLoaded}
          error={
            listError
              ? `The company workspace registry could not be read, so this is not an empty list. (${listError})`
              : null
          }
          empty={companiesLoaded && companies.length === 0}
          emptyState={
            <EmptyState title="No companies yet" hint="Create one to provision its workspace." />
          }
          skeleton={<span className="text-xs text-agent-ink-secondary">Loading companies…</span>}
          onRetry={() => void refresh()}
        >
          <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
            {companies.map((company) => (
              <CompanyDirectoryCard
                key={company.id}
                entry={workspaceCompanyEntry(company)}
                variant="card"
                onSelect={() => void open(company.slug)}
                meta={
                  <span className="flex flex-wrap gap-2 text-xs text-agent-ink-tertiary">
                    <span>{company.bots} bots</span>
                    <span>{company.projects} projects</span>
                    <span>{company.cards} cards</span>
                    <span>{company.rooms} rooms</span>
                  </span>
                }
                action={
                  <span className="text-xs font-semibold text-agent-accent-1">
                    View full company →
                  </span>
                }
              />
            ))}
          </div>
        </StateBoundary>
      </section>
    );
  }

  const summary = companies.find((company) => company.slug === selected);
  const activeBoard = board ?? view?.board ?? null;

  return (
    <section aria-label="Company workspace" className="min-w-0 space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button variant="ghost" size="sm" onClick={closeCompany}>
          ← All companies
        </Button>
        <div className="flex flex-wrap items-center gap-2">
          {editingCompany ? (
            <>
              <input
                value={editCompanyName}
                onChange={(event) => setEditCompanyName(event.target.value)}
                placeholder="Company name"
                aria-label="Company name"
                className={`${inputCls} max-w-52`}
              />
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void renameCompany()}
                disabled={busy || !editCompanyName.trim()}
              >
                Save name
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setEditingCompany(false)}
                disabled={busy}
              >
                Cancel
              </Button>
            </>
          ) : (
            <>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  setEditCompanyName(summary?.name ?? view?.company.name ?? "");
                  setEditingCompany(true);
                }}
              >
                Rename
              </Button>
              {confirmingDelete ? (
                <>
                  <Button
                    variant="danger"
                    size="sm"
                    onClick={() => void removeCompany()}
                    disabled={busy}
                  >
                    Confirm delete
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => setConfirmingDelete(false)}
                    disabled={busy}
                  >
                    Keep
                  </Button>
                </>
              ) : (
                <Button variant="danger" size="sm" onClick={() => setConfirmingDelete(true)}>
                  Delete
                </Button>
              )}
            </>
          )}
        </div>
        {view ? (
          <nav
            aria-label="Open company workspace in top navigation"
            className="flex flex-wrap gap-2"
          >
            <Button
              variant="secondary"
              size="sm"
              onClick={() => navigateToWorkspace("projects", "projects")}
            >
              Open Projects
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onClick={() =>
                navigateToWorkspace(
                  "kanban",
                  "board",
                  boardProject ? { projectId: boardProject } : {},
                )
              }
            >
              Open Board
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onClick={() =>
                navigateToWorkspace(
                  "messages",
                  "rooms",
                  room?.room.name ? { roomName: room.room.name } : {},
                )
              }
            >
              Open Messages
            </Button>
          </nav>
        ) : null}
      </div>

      {actionError ? <ErrorBox message={actionError} /> : null}

      <StateBoundary
        loading={!view && busy && !viewError}
        error={
          viewError
            ? `The company workspace could not be read, so nothing here is measured. (${viewError})`
            : null
        }
        empty={!view && !busy}
        emptyState={
          <EmptyState
            title="Company details are unavailable"
            hint="The workspace returned no company for this selection."
          />
        }
        skeleton={
          <span className="text-xs text-agent-ink-secondary">Loading company details…</span>
        }
        onRetry={() => {
          if (selected) void open(selected);
        }}
      >
        {view ? (
          <div className="space-y-4">
            <SettingsCard
              title={view.company.name}
              description={view.company.description || "No company description has been added."}
            >
              <SettingsRow label="Archetype" description="How this company is organised.">
                <span className="text-sm text-agent-ink-primary">
                  {summary?.archetype.replaceAll("_", " ") ?? "unavailable"}
                </span>
              </SettingsRow>
              <SettingsRow label="Status" description="The registry's own status for this company.">
                <span className="text-sm text-agent-ink-primary">
                  {summary?.status ?? "unavailable"}
                </span>
              </SettingsRow>
              <SettingsRow label="Company id" description={`Slug: ${view.company.slug}`}>
                <span className="text-sm text-agent-ink-primary">{view.company.company_id}</span>
              </SettingsRow>
              <SettingsRow label="Delivery" description="Measured from the company board.">
                <span className="text-sm text-agent-ink-primary">
                  {view.metrics.total_cards} cards · {view.metrics.done_cards} done ·{" "}
                  {(view.metrics.completion_ratio * 100).toFixed(0)}% complete
                </span>
              </SettingsRow>
              <SettingsRow label="Automation" description="Only when analytics answered.">
                {analytics ? (
                  <span className="text-sm text-agent-ink-primary">
                    {analytics.automation_runs} runs · load balance{" "}
                    {Math.round(analytics.balance * 100)}%
                  </span>
                ) : (
                  <span className="text-xs text-agent-ink-tertiary">analytics not reported</span>
                )}
              </SettingsRow>
            </SettingsCard>

            <PageTabs
              id={tabsBaseId}
              aria-label="Company workspace sections"
              variant="segmented"
              value={tab}
              onChange={(id) => {
                const next = TABS.find((entry) => entry.id === id);
                if (next) setTab(next.id);
              }}
              getPanelId={(tabId) => pageTabIds(tabsBaseId, tabId).panel}
              items={TABS.map((entry) => {
                const count =
                  entry.id === "bots"
                    ? view.bots.length
                    : entry.id === "projects"
                      ? view.projects.length
                      : entry.id === "board"
                        ? (activeBoard?.cards.length ?? null)
                        : entry.id === "rooms"
                          ? view.rooms.length
                          : null;
                return { id: entry.id, label: entry.label, count };
              })}
            />

            <WorkspaceTabPanel id="overview" active={tab} baseId={tabsBaseId}>
              <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
                {[
                  ["Bots", view.bots.length],
                  ["Projects", view.projects.length],
                  ["Cards", view.metrics.total_cards],
                  ["Rooms", view.rooms.length],
                  ["Completed", view.metrics.done_cards],
                  ["In progress", view.metrics.in_progress_cards],
                ].map(([label, value]) => (
                  <Metric key={String(label)} label={String(label)} value={String(value)} />
                ))}
              </div>

              <WorkspaceCard
                title="Company profile"
                description="What the workspace answered about this company."
              >
                <dl className="space-y-1 text-xs">
                  <div className="flex justify-between gap-3">
                    <dt className="text-agent-ink-tertiary">Company id</dt>
                    <dd className="text-agent-ink-primary">{view.company.company_id}</dd>
                  </div>
                  <div className="flex justify-between gap-3">
                    <dt className="text-agent-ink-tertiary">Slug</dt>
                    <dd className="text-agent-ink-primary">{view.company.slug}</dd>
                  </div>
                  <div className="flex justify-between gap-3">
                    <dt className="text-agent-ink-tertiary">Blueprint</dt>
                    <dd className="text-agent-ink-primary">
                      {summary?.archetype.replaceAll("_", " ") ?? "unavailable"}
                    </dd>
                  </div>
                  <div className="flex justify-between gap-3">
                    <dt className="text-agent-ink-tertiary">Status</dt>
                    <dd className="text-agent-ink-primary">{summary?.status ?? "unavailable"}</dd>
                  </div>
                </dl>
              </WorkspaceCard>

              <WorkspaceCard
                title="Delivery health"
                description="Completion, blocked and review counts from the board read."
              >
                <p className="text-xs text-agent-ink-secondary">
                  {(view.metrics.completion_ratio * 100).toFixed(0)}% complete ·{" "}
                  {view.metrics.blocked_cards} blocked · {view.metrics.review_cards} in review
                </p>
                <Meter percent={view.metrics.completion_ratio * 100} />
                {analytics ? (
                  <p className="text-xs text-agent-ink-secondary">
                    {analytics.automation_runs} automation runs · workload balance{" "}
                    {(analytics.balance * 100).toFixed(0)}%
                  </p>
                ) : null}
                {analytics ? (
                  <p className="text-xs text-agent-ink-secondary">
                    {analytics.cards_done} completed cards · average cycle{" "}
                    {analytics.average_cycle_hours.toFixed(1)} hours ·{" "}
                    {analytics.wip_breaches.length} WIP breaches
                  </p>
                ) : null}
              </WorkspaceCard>

              <WorkspaceCard
                title="Projects"
                description="Each project and its milestone progress."
              >
                {view.projects.length === 0 ? (
                  <p className="text-xs text-agent-ink-tertiary">No projects yet.</p>
                ) : (
                  <ul className="space-y-2">
                    {view.projects.map((project) => (
                      <li
                        key={project.id}
                        className="flex flex-wrap items-center justify-between gap-2 text-xs"
                      >
                        <span className="font-semibold text-agent-ink-primary">{project.name}</span>
                        <span className="text-agent-ink-tertiary">
                          {project.milestones.filter((milestone) => milestone.done).length}/
                          {project.milestones.length} milestones ·{" "}
                          {project.status.replaceAll("_", " ")}
                        </span>
                      </li>
                    ))}
                  </ul>
                )}
              </WorkspaceCard>
            </WorkspaceTabPanel>

            <WorkspaceTabPanel id="bots" active={tab} baseId={tabsBaseId}>
              {view.bots.length === 0 ? (
                <EmptyState
                  title="No bots in this company"
                  hint="Provision one through the company blueprint or the Bots workspace."
                />
              ) : (
                <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
                  {view.bots.map((bot) => (
                    <BotCard key={bot.id} bot={bot} onMessage={() => void openDirect(bot)} />
                  ))}
                </div>
              )}
            </WorkspaceTabPanel>

            <WorkspaceTabPanel id="projects" active={tab} baseId={tabsBaseId}>
              <WorkspaceCard
                title="New project"
                description="Projects belong to this company workspace."
              >
                <div className="flex flex-wrap gap-2">
                  <input
                    aria-label="New project name"
                    value={projectName}
                    onChange={(event) => setProjectName(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void createProject();
                    }}
                    placeholder="New project name"
                    className={`${inputCls} min-w-48 flex-1`}
                  />
                  <Button
                    size="sm"
                    disabled={busy || !projectName.trim()}
                    onClick={() => void createProject()}
                  >
                    Add project
                  </Button>
                </div>
              </WorkspaceCard>
              {view.projects.length === 0 ? (
                <EmptyState title="No projects yet" hint="Add one above to start planning work." />
              ) : (
                <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
                  {view.projects.map((project) => (
                    <WorkspaceCard
                      key={project.id}
                      title={project.name}
                      description={project.summary}
                    >
                      <p className="text-xs text-agent-ink-tertiary">
                        {project.status.replaceAll("_", " ")}
                        {project.lead_bot
                          ? ` · Lead ${view.bots.find((bot) => bot.id === project.lead_bot)?.name ?? project.lead_bot}`
                          : ""}
                      </p>
                      {project.milestones.length > 0 ? (
                        <ul className="space-y-0.5 text-xs text-agent-ink-secondary">
                          {project.milestones.map((milestone) => (
                            <li key={milestone.id}>
                              {milestone.done ? "✓" : "○"} {milestone.title}
                            </li>
                          ))}
                        </ul>
                      ) : null}
                      <div className="flex flex-wrap gap-2">
                        <Button
                          variant="secondary"
                          size="sm"
                          disabled={busy}
                          onClick={() =>
                            onNavigate
                              ? navigateToWorkspace("kanban", "board", { projectId: project.id })
                              : void openProjectBoard(project.id)
                          }
                        >
                          Open project in Board
                        </Button>
                        <Button
                          variant="secondary"
                          size="sm"
                          disabled={busy}
                          onClick={() =>
                            navigateToWorkspace("projects", "projects", { projectId: project.id })
                          }
                        >
                          Open in Projects
                        </Button>
                      </div>
                    </WorkspaceCard>
                  ))}
                </div>
              )}
            </WorkspaceTabPanel>

            <WorkspaceTabPanel id="board" active={tab} baseId={tabsBaseId}>
              {boardError ? (
                <ErrorBox
                  message={`The board could not be read, so it is not an empty board. (${boardError})`}
                  onRetry={() => void filterBoard(boardProject)}
                />
              ) : null}
              <WorkspaceCard
                title="Board filters"
                description="The board is scoped to this company."
              >
                <div className="flex flex-wrap gap-2">
                  <select
                    aria-label="Filter board by project"
                    value={boardProject}
                    disabled={busy}
                    onChange={(event) => void filterBoard(event.target.value)}
                    className={`${inputCls} min-w-52`}
                  >
                    <option value="">All projects</option>
                    {view.projects.map((project) => (
                      <option key={project.id} value={project.id}>
                        {project.name}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="flex flex-wrap gap-2">
                  <input
                    aria-label="New kanban card title"
                    value={cardTitle}
                    onChange={(event) => setCardTitle(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void createCard();
                    }}
                    placeholder="New kanban card"
                    className={`${inputCls} min-w-48 flex-1`}
                  />
                  <Button
                    size="sm"
                    disabled={busy || !cardTitle.trim()}
                    onClick={() => void createCard()}
                  >
                    Add card
                  </Button>
                </div>
              </WorkspaceCard>
              {activeBoard === null ? (
                <EmptyState
                  title="No board"
                  hint="The workspace returned no board for this company."
                />
              ) : (
                <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
                  {activeBoard.columns.map((column) => {
                    const cards = activeBoard.cards.filter((card) => card.column_id === column.id);
                    return (
                      <WorkspaceCard
                        key={column.id}
                        title={`${column.label} · ${cards.length}`}
                        description={column.hint}
                      >
                        {cards.length === 0 ? (
                          <p className="text-xs text-agent-ink-tertiary">
                            No cards in this column.
                          </p>
                        ) : (
                          <ul className="space-y-2">
                            {cards.map((card) => {
                              const next = nextColumn(card.status);
                              return (
                                <li
                                  key={card.id}
                                  className="rounded-xl border border-agent-line-subtle p-2.5"
                                >
                                  <div className="text-xs font-semibold text-agent-ink-primary">
                                    {card.title}
                                  </div>
                                  {card.description ? (
                                    <p className="mt-1 text-xs text-agent-ink-secondary">
                                      {card.description}
                                    </p>
                                  ) : null}
                                  <p className="text-xs text-agent-ink-tertiary">
                                    {card.priority}
                                    {card.assignee ? ` · ${card.assignee}` : ""}
                                  </p>
                                  {next ? (
                                    <Button
                                      variant="secondary"
                                      size="sm"
                                      className="mt-1.5"
                                      onClick={() => void move(card.id, next)}
                                    >
                                      Move to {next.replace("_", " ")}
                                    </Button>
                                  ) : null}
                                </li>
                              );
                            })}
                          </ul>
                        )}
                      </WorkspaceCard>
                    );
                  })}
                </div>
              )}
            </WorkspaceTabPanel>

            <WorkspaceTabPanel id="rooms" active={tab} baseId={tabsBaseId}>
              {roomError ? (
                <ErrorBox
                  message={`The room could not be read. (${roomError})`}
                  {...(room ? { onRetry: () => void openRoom(room.room.name) } : {})}
                />
              ) : null}
              <WorkspaceCard
                title="Rooms"
                description="Group rooms and direct conversations in this company."
              >
                {view.rooms.length === 0 ? (
                  <p className="text-xs text-agent-ink-tertiary">
                    No rooms have been provisioned yet.
                  </p>
                ) : (
                  <ul className="space-y-2">
                    {view.rooms.map((entry) => {
                      const roomLabel = companyRoomTitle(entry.name, entry.category, view.bots);
                      return (
                        <li
                          key={entry.name}
                          className="space-y-1.5 rounded-xl border border-agent-line-subtle p-3"
                        >
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-xs font-semibold text-agent-ink-primary">
                              {roomLabel}
                            </span>
                            <span className="text-xs text-agent-ink-tertiary">
                              {entry.category ?? "room"} · {entry.members} members ·{" "}
                              {entry.messages} messages
                              {entry.category === "direct" ? " · 1:1" : ""}
                            </span>
                          </div>
                          <p className="text-xs text-agent-ink-secondary">
                            {entry.purpose} · {entry.mode}
                          </p>
                          <div className="flex flex-wrap gap-2">
                            <Button
                              variant={room?.room.name === entry.name ? "primary" : "secondary"}
                              size="sm"
                              onClick={() => void openRoom(entry.name)}
                            >
                              Open chat
                            </Button>
                            <Button
                              variant="secondary"
                              size="sm"
                              onClick={() =>
                                navigateToWorkspace("messages", "rooms", { roomName: entry.name })
                              }
                            >
                              Open in Messages
                            </Button>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </WorkspaceCard>

              {room
                ? (() => {
                    const activeRoomTitle = companyRoomTitle(
                      room.room.name,
                      room.room.category,
                      view.bots,
                      room.room.description ?? room.room.name,
                    );
                    return (
                      <WorkspaceCard
                        title={activeRoomTitle}
                        description="The conversation as the server returned it."
                      >
                        <div className="max-h-64 space-y-1.5 overflow-y-auto">
                          {room.messages.length === 0 ? (
                            <p className="text-xs text-agent-ink-tertiary">
                              No messages have been posted here yet.
                            </p>
                          ) : (
                            room.messages.map((message) => (
                              <p key={message.id} className="text-xs text-agent-ink-primary">
                                <strong>{message.sender}</strong>: {message.content}
                                <span className="ml-1.5 text-agent-ink-tertiary">
                                  {message.kind} · {new Date(message.at).toLocaleString()}
                                </span>
                              </p>
                            ))
                          )}
                        </div>
                        <div className="flex flex-wrap gap-2">
                          <input
                            value={draft}
                            onChange={(event) => setDraft(event.target.value)}
                            placeholder={
                              room.room.category === "direct"
                                ? "Message this bot"
                                : "Message the room"
                            }
                            aria-label={
                              room.room.category === "direct"
                                ? "Message this bot"
                                : "Message the room"
                            }
                            className={`${inputCls} min-w-48 flex-1`}
                          />
                          <Button size="sm" onClick={() => void send()}>
                            Send
                          </Button>
                        </div>
                      </WorkspaceCard>
                    );
                  })()
                : null}
            </WorkspaceTabPanel>
          </div>
        ) : null}
      </StateBoundary>
    </section>
  );
}

function BotCard({ bot, onMessage }: { bot: Bot; onMessage: () => void }) {
  return (
    <section
      aria-label={bot.name}
      className="space-y-2 rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4"
    >
      <div className="flex items-start justify-between gap-2">
        <h3 className="text-sm font-semibold text-agent-ink-primary">{bot.name}</h3>
        <span className="text-xs text-agent-ink-tertiary">{bot.status.replace("_", " ")}</span>
      </div>
      <p className="text-xs text-agent-ink-secondary">{bot.title}</p>
      <Meter percent={bot.workload_percent} attention={bot.workload_percent >= 100} />
      <div className="text-xs text-agent-ink-tertiary">
        {bot.active_cards} active · {bot.department_name}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button variant="secondary" size="sm" onClick={onMessage}>
          Open direct chat
        </Button>
        {/*
          The employee is a bot profile, so its profile is one click away. The
          profile id is the exact handle; the name is the fallback for a roster
          that predates profiles.
        */}
        <Link
          to={`/bots/${encodeURIComponent(bot.profile_id ?? bot.name.toLowerCase())}`}
          className="inline-flex h-8 items-center rounded-lg border border-agent-line-default px-3 text-xs font-semibold text-agent-ink-primary transition-colors dur-fast hover:bg-agent-surface-raised"
        >
          Open bot profile
        </Link>
      </div>
    </section>
  );
}
