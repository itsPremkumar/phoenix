import { useCallback, useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";

import {
  createWorkspaceApi,
  type Bot,
  type CompanyAnalytics,
  type CompanyRoom,
  type CompanySummary,
  type CompanyWorkspaceNavigationRequest,
  type CompanyWorkspaceOpenRequest,
  type CompanyWorkspaceTab,
  type WorkspaceApi,
  type WorkspaceView,
} from "../../lib/workspace-api";

type Tab = CompanyWorkspaceTab;

const TABS: { id: Tab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "bots", label: "Bots" },
  { id: "projects", label: "Projects" },
  { id: "board", label: "Board" },
  { id: "rooms", label: "Messages" },
];

const styles = {
  row: (active: boolean) =>
    ({
      display: "flex",
      justifyContent: "space-between",
      gap: 8,
      padding: "10px 12px",
      borderRadius: 10,
      border: active ? "1px solid #2f6feb" : "1px solid rgba(127,127,127,0.25)",
      background: active ? "rgba(47,111,235,0.10)" : "transparent",
      cursor: "pointer",
      textAlign: "left" as const,
      width: "100%",
    }) as const,
  panel: { flex: 1, minWidth: 0, display: "grid", gap: 16 } as const,
  tabs: { display: "flex", gap: 6, flexWrap: "wrap" } as const,
  tab: (active: boolean) =>
    ({
      padding: "6px 12px",
      borderRadius: 999,
      border: "1px solid rgba(127,127,127,0.3)",
      background: active ? "rgba(47,111,235,0.16)" : "transparent",
      cursor: "pointer",
      fontSize: 13,
    }) as const,
  grid: { display: "grid", gap: 10, gridTemplateColumns: "repeat(auto-fill, minmax(220px, 1fr))" } as const,
  card: { border: "1px solid rgba(127,127,127,0.25)", borderRadius: 12, padding: 12 } as const,
  muted: { opacity: 0.7, fontSize: 12 } as const,
  bar: { height: 6, borderRadius: 999, background: "rgba(127,127,127,0.25)", overflow: "hidden" } as const,
  directory: { display: "grid", gap: 16 } as const,
  directoryGrid: { display: "grid", gap: 10, gridTemplateColumns: "repeat(auto-fill, minmax(250px, 1fr))" } as const,
};

export function CompanyWorkspacePanel({
  api,
  openCompanyRequest,
  onOpenCompanyRequestHandled,
  onNavigate,
  onCompaniesLoaded,
}: {
  api?: WorkspaceApi;
  openCompanyRequest?: CompanyWorkspaceOpenRequest | null;
  onOpenCompanyRequestHandled?: () => void;
  onNavigate?: (request: CompanyWorkspaceNavigationRequest) => void;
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
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Company edit/delete. Renaming writes through PUT, deleting takes a second
  // click to confirm because a deleted company cannot come back.
  const [editingCompany, setEditingCompany] = useState(false);
  const [editCompanyName, setEditCompanyName] = useState("");
  const [confirmingDelete, setConfirmingDelete] = useState(false);

  const refresh = useCallback(async () => {
    setBusy(true);
    try {
      const rows = await client.listCompanies();
      setCompanies(rows);
      onCompaniesLoaded?.(rows.length);
      setError(null);
      return rows;
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not load companies.");
      return [];
    } finally {
      setBusy(false);
      setCompaniesLoaded(true);
    }
  }, [client, onCompaniesLoaded]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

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
        // Keep current view on background refresh error
      }
    };
    const onRefresh = () => {
      void syncSelected();
    };
    window.addEventListener("phoenix:workspace-refresh", onRefresh);
    const timer = window.setInterval(() => {
      if (typeof document === "undefined" || document.visibilityState === "visible") {
        void syncSelected();
      }
    }, 15_000);
    return () => {
      window.removeEventListener("phoenix:workspace-refresh", onRefresh);
      window.clearInterval(timer);
    };
  }, [refresh, client, selected, tab, boardProject]);

  useEffect(() => {
    const request = openCompanyRequest;
    if (!request || !companiesLoaded) return;
    const match = companies.find((company) => company.id === request.companyId);
    if (match) {
      setError(null);
      void open(match.slug, request);
      onOpenCompanyRequestHandled?.();
    } else {
      // A core Company OS id won't match a plugin id. Do NOT acknowledge the
      // request here — the parent CompanySection owns that case and will
      // open it from the core list. Acking here silently dropped the request.
    }
    // A nonce is an event; acknowledge it after resolving it against the current list.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [openCompanyRequest, companies, companiesLoaded]);

  const open = useCallback(
    async (company: string, request?: CompanyWorkspaceOpenRequest) => {
      setSelected(company);
      setTab(request?.tab ?? "overview");
      setView(null);
      setBoard(null);
      setBoardProject(request?.projectId ?? "");
      setAnalytics(null);
      setRoom(null);
      setError(null);
      setBusy(true);
      setEditingCompany(false);
      setConfirmingDelete(false);
      setEditCompanyName("");
      try {
        const [nextView, nextAnalytics, nextBoard, nextRoom] = await Promise.all([
          client.workspace(company),
          client.analytics(company),
          request?.tab === "board" ? client.board(company, request.projectId) : Promise.resolve(null),
          request?.tab === "rooms" && request.roomName
            ? client.readRoom(company, request.roomName)
            : Promise.resolve(null),
        ]);
        setView(nextView);
        setBoard(nextBoard?.board ?? nextView.board);
        setAnalytics(nextAnalytics);
        setRoom(nextRoom);
        setError(null);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : "Could not load the workspace.");
      } finally {
        setBusy(false);
      }
    },
    [client],
  );

  const createCompany = useCallback(async () => {
    if (!companyName.trim()) {
      setError("Enter a company name.");
      return;
    }
    setBusy(true);
    try {
      const result = await client.createCompany({
        name: companyName.trim(),
        blueprint,
        tagline: tagline.trim() || undefined,
      });
      setCompanyName("");
      setTagline("");
      const rows = await refresh();
      const created = rows.find((company) => company.slug === result.company.slug);
      if (!created) setError("Company was created, but it was not returned by the refreshed list.");
      else setCreating(false);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not create the company.");
    } finally {
      setBusy(false);
    }
  }, [blueprint, client, companyName, open, refresh, tagline]);

  const renameCompany = useCallback(async () => {
    if (!selected) return;
    if (!editCompanyName.trim()) {
      setError("Enter a company name.");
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
      setError(failure instanceof Error ? failure.message : "Could not rename the company.");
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
      setError(failure instanceof Error ? failure.message : "Could not delete the company.");
      setConfirmingDelete(false);
    } finally {
      setBusy(false);
    }
  }, [client, refresh, selected]);

  const openRoom = useCallback(
    async (name: string) => {
      if (!selected) return;
      try {
        setRoom(await client.readRoom(selected, name));
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : "Could not read the room.");
      }
    },
    [client, selected],
  );

  const openDirect = useCallback(
    async (bot: Bot) => {
      if (!selected) return;
      setBusy(true);
      try {
        setRoom(await client.directRoom(selected, bot.id));
        const nextView = await client.workspace(selected);
        setView(nextView);
        setBoard(nextView.board);
        setBoardProject("");
        setTab("rooms");
        setError(null);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : "Could not open the direct chat.");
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
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not create the project.");
    } finally {
      setBusy(false);
    }
  }, [client, projectName, selected]);

  const createCard = useCallback(async () => {
    if (!selected || !cardTitle.trim()) return;
    setBusy(true);
    try {
      await client.createCard(selected, { title: cardTitle.trim(), project_id: boardProject || undefined });
      setCardTitle("");
      const [nextView, nextAnalytics] = await Promise.all([
        client.workspace(selected),
        client.analytics(selected),
      ]);
      const nextBoard = await client.board(selected, boardProject || undefined);
      setView(nextView);
      setBoard(nextBoard.board);
      setAnalytics(nextAnalytics);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not create the kanban card.");
    } finally {
      setBusy(false);
    }
  }, [boardProject, cardTitle, client, selected]);

  const openProjectBoard = useCallback(async (projectId: string) => {
    if (!selected) return;
    setBusy(true);
    try {
      const result = await client.board(selected, projectId);
      setBoard(result.board);
      setBoardProject(projectId);
      setTab("board");
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not open the project board.");
    } finally {
      setBusy(false);
    }
  }, [client, selected]);

  const filterBoard = useCallback(async (projectId: string) => {
    if (!selected) return;
    setBusy(true);
    try {
      const result = await client.board(selected, projectId || undefined);
      setBoard(result.board);
      setBoardProject(projectId);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not filter the company board.");
    } finally {
      setBusy(false);
    }
  }, [client, selected]);

  const navigateToWorkspace = (destination: "projects" | "kanban" | "messages", targetTab: Tab, options?: { projectId?: string; roomName?: string }) => {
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
      setError(failure instanceof Error ? failure.message : "Could not post the message.");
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
        setError(failure instanceof Error ? failure.message : "Could not move the card.");
      }
    },
    [boardProject, client, selected],
  );

  const nextColumn = (status: string): string | null => {
    const columns = view?.board.columns ?? [];
    const index = columns.findIndex((column) => column.id === status);
    if (index < 0 || index + 1 >= columns.length) return null;
    return columns[index + 1].id;
  };

  if (!selected) {
    return (
      <section style={styles.directory}>
        {error && (
          <p role="alert" style={{ color: "#b42318", fontSize: 13 }}>
            {error}
          </p>
        )}
        <header style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
          <div>
            <h3 style={{ margin: 0 }}>Your companies</h3>
            <p style={styles.muted}>Choose a company to open its complete workspace and details.</p>
          </div>
          <div style={{ display: "flex", gap: 8 }}>
            <button type="button" onClick={() => void refresh()} disabled={busy} style={styles.tab(false)}>
              Refresh
            </button>
            <button type="button" onClick={() => setCreating((value) => !value)} disabled={busy} style={styles.tab(true)}>
              {creating ? "Cancel" : "+ Create new company"}
            </button>
          </div>
        </header>

        {creating && (
          <form
            onSubmit={(event) => { event.preventDefault(); void createCompany(); }}
            style={{ display: "grid", gap: 8, maxWidth: 560, padding: 14, border: "1px solid rgba(127,127,127,0.25)", borderRadius: 12 }}
          >
            <strong>Create a company</strong>
            <input
              aria-label="Company name"
              value={companyName}
              onChange={(event) => setCompanyName(event.target.value)}
              placeholder="Company name"
              autoFocus
              style={{ padding: "9px 10px", borderRadius: 8, border: "1px solid rgba(127,127,127,0.3)" }}
            />
            <select
              aria-label="Company blueprint"
              value={blueprint}
              onChange={(event) => setBlueprint(event.target.value)}
              style={{ padding: "9px 10px", borderRadius: 8, border: "1px solid rgba(127,127,127,0.3)" }}
            >
              <option value="software_agency">Software agency</option>
              <option value="design_studio">Design studio</option>
              <option value="research_lab">Research lab</option>
            </select>
            <input
              aria-label="Company tagline"
              value={tagline}
              onChange={(event) => setTagline(event.target.value)}
              placeholder="Tagline (optional)"
              style={{ padding: "9px 10px", borderRadius: 8, border: "1px solid rgba(127,127,127,0.3)" }}
            />
            <button type="submit" disabled={busy || !companyName.trim()} style={styles.tab(true)}>
              {busy ? "Creating…" : "Create company"}
            </button>
          </form>
        )}

        {busy && companies.length === 0 && <p style={styles.muted}>Loading companies…</p>}
        {!busy && companies.length === 0 && (
          <p style={styles.muted}>No companies yet. Create one to provision its workspace.</p>
        )}
        <div style={styles.directoryGrid}>
          {companies.map((company) => (
            <button
              key={company.id}
              type="button"
              onClick={() => void open(company.slug)}
              style={{ ...styles.card, textAlign: "left", cursor: "pointer", display: "grid", gap: 8 }}
            >
              <span style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
                <strong style={{ fontSize: 15 }}>{company.name}</strong>
                <span style={{ ...styles.muted, textTransform: "capitalize" }}>{company.status}</span>
              </span>
              <span style={{ ...styles.muted, textTransform: "capitalize" }}>{company.archetype.replaceAll("_", " ")}</span>
              <span style={{ display: "flex", gap: 10, flexWrap: "wrap", fontSize: 12 }}>
                <span>{company.bots} bots</span>
                <span>{company.projects} projects</span>
                <span>{company.cards} cards</span>
                <span>{company.rooms} rooms</span>
              </span>
              <span style={{ ...styles.muted, color: "#2f6feb" }}>View full company →</span>
            </button>
          ))}
        </div>
      </section>
    );
  }

  return (
    <section style={{ display: "grid", gap: 16 }}>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
        <button type="button" style={styles.tab(false)} onClick={() => { setSelected(null); setView(null); setRoom(null); setError(null); setEditingCompany(false); setConfirmingDelete(false); }}>
          ← All companies
        </button>
        {selected && (
          <span style={{ display: "flex", gap: 6, alignItems: "center", flexWrap: "wrap" }}>
            {editingCompany ? (
              <>
                <input
                  value={editCompanyName}
                  onChange={(event) => setEditCompanyName(event.target.value)}
                  placeholder="Company name"
                  aria-label="Company name"
                  style={{ ...styles.tab(false), minWidth: 180, background: "inherit" }}
                />
                <button type="button" style={styles.tab(false)} onClick={() => void renameCompany()} disabled={busy || !editCompanyName.trim()}>
                  Save name
                </button>
                <button type="button" style={styles.tab(false)} onClick={() => setEditingCompany(false)} disabled={busy}>
                  Cancel
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  style={styles.tab(false)}
                  onClick={() => { setEditCompanyName(companies.find((company) => company.slug === selected)?.name ?? view?.company.name ?? ""); setEditingCompany(true); }}
                >
                  Rename
                </button>
                {confirmingDelete ? (
                  <>
                    <button type="button" style={{ ...styles.tab(false), color: "#b42318" }} onClick={() => void removeCompany()} disabled={busy}>
                      Confirm delete
                    </button>
                    <button type="button" style={styles.tab(false)} onClick={() => setConfirmingDelete(false)} disabled={busy}>
                      Keep
                    </button>
                  </>
                ) : (
                  <button type="button" style={{ ...styles.tab(false), color: "#b42318" }} onClick={() => setConfirmingDelete(true)}>
                    Delete
                  </button>
                )}
              </>
            )}
          </span>
        )}
        {view && (
          <nav aria-label="Open company workspace in top navigation" style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
            <button type="button" style={styles.tab(false)} onClick={() => navigateToWorkspace("projects", "projects")}>Open Projects</button>
            <button type="button" style={styles.tab(false)} onClick={() => navigateToWorkspace("kanban", "board", { projectId: boardProject || undefined })}>Open Board</button>
            <button type="button" style={styles.tab(false)} onClick={() => navigateToWorkspace("messages", "rooms", { roomName: room?.room.name })}>Open Messages</button>
          </nav>
        )}
      </div>
      <div style={styles.panel}>
        {error && (
          <p role="alert" style={{ color: "#b42318", fontSize: 13 }}>
            {error}
          </p>
        )}
        {!view && <p style={styles.muted}>{busy ? "Loading company details…" : "Company details are unavailable."}</p>}
        {view && (
          <>
            <header style={{ display: "grid", gap: 4 }}>
              <h3 style={{ margin: 0 }}>{view.company.name}</h3>
              <span style={styles.muted}>{view.company.description}</span>
              <span style={styles.muted}>
                {companies.find((company) => company.slug === selected)?.archetype.replaceAll("_", " ") ?? "Company"}
                {" · "}{companies.find((company) => company.slug === selected)?.status ?? "status unavailable"}
              </span>
              <div style={{ display: "flex", gap: 16, fontSize: 13, flexWrap: "wrap" }}>
                <span>{view.metrics.total_cards} cards</span>
                <span>{view.metrics.done_cards} done</span>
                <span>{(view.metrics.completion_ratio * 100).toFixed(0)}% complete</span>
                {analytics && <span>{analytics.automation_runs} automation runs</span>}
                {analytics && <span>load balance {(analytics.balance * 100).toFixed(0)}%</span>}
              </div>
            </header>

            <nav style={styles.tabs}>
              {TABS.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  style={styles.tab(tab === entry.id)}
                  onClick={() => setTab(entry.id)}
                >
                  {entry.label}
                </button>
              ))}
            </nav>

            {tab === "bots" && (
              <div style={styles.grid}>
                {view.bots.map((bot) => (
                  <BotCard key={bot.id} bot={bot} onMessage={() => void openDirect(bot)} />
                ))}
              </div>
            )}

            {tab === "overview" && (
              <div style={{ display: "grid", gap: 14 }}>
                <div style={styles.grid}>
                  {[
                    ["Bots", view.bots.length],
                    ["Projects", view.projects.length],
                    ["Cards", view.metrics.total_cards],
                    ["Rooms", view.rooms.length],
                    ["Completed", view.metrics.done_cards],
                    ["In progress", view.metrics.in_progress_cards],
                  ].map(([label, value]) => (
                    <article key={label} style={styles.card}>
                      <span style={styles.muted}>{label}</span>
                      <strong style={{ display: "block", fontSize: 22, marginTop: 4 }}>{value}</strong>
                    </article>
                  ))}
                </div>
                <article style={styles.card}>
                  <strong>Company profile</strong>
                  <p style={styles.muted}>{view.company.description || "No company description has been added."}</p>
                  <div style={styles.muted}>Company ID: {view.company.company_id} · Slug: {view.company.slug}</div>
                  <div style={styles.muted}>
                    Blueprint: {companies.find((company) => company.slug === selected)?.archetype.replaceAll("_", " ") ?? "unavailable"}
                    {" · "}Status: {companies.find((company) => company.slug === selected)?.status ?? "unavailable"}
                  </div>
                </article>
                <article style={styles.card}>
                  <strong>Delivery health</strong>
                  <p style={styles.muted}>
                    {(view.metrics.completion_ratio * 100).toFixed(0)}% complete · {view.metrics.blocked_cards} blocked · {view.metrics.review_cards} in review
                  </p>
                  <div style={styles.bar}>
                    <div style={{ width: `${Math.max(0, Math.min(100, view.metrics.completion_ratio * 100))}%`, height: "100%", background: "#2f6feb" }} />
                  </div>
                  {analytics && <p style={styles.muted}>{analytics.automation_runs} automation runs · workload balance {(analytics.balance * 100).toFixed(0)}%</p>}
                  {analytics && (
                    <p style={styles.muted}>
                      {analytics.cards_done} completed cards · average cycle {analytics.average_cycle_hours.toFixed(1)} hours · {analytics.wip_breaches.length} WIP breaches
                    </p>
                  )}
                </article>
                <article style={styles.card}>
                  <strong>Projects</strong>
                  <div style={{ display: "grid", gap: 8, marginTop: 10 }}>
                    {view.projects.map((project) => (
                      <div key={project.id} style={{ display: "flex", justifyContent: "space-between", gap: 10, fontSize: 13 }}>
                        <span>{project.name}</span>
                        <span style={styles.muted}>{project.milestones.filter((milestone) => milestone.done).length}/{project.milestones.length} milestones · {project.status.replaceAll("_", " ")}</span>
                      </div>
                    ))}
                    {view.projects.length === 0 && <span style={styles.muted}>No projects yet.</span>}
                  </div>
                </article>
              </div>
            )}

            {tab === "projects" && (
              <div style={{ display: "grid", gap: 12 }}>
                <div style={{ display: "flex", gap: 8 }}>
                  <input
                    aria-label="New project name"
                    value={projectName}
                    onChange={(event) => setProjectName(event.target.value)}
                    onKeyDown={(event) => { if (event.key === "Enter") void createProject(); }}
                    placeholder="New project name"
                    style={{ flex: 1, padding: "8px 10px", borderRadius: 8, border: "1px solid rgba(127,127,127,0.3)" }}
                  />
                  <button type="button" style={styles.tab(true)} disabled={busy || !projectName.trim()} onClick={() => void createProject()}>
                    Add project
                  </button>
                </div>
                <div style={styles.grid}>
                  {view.projects.map((project) => (
                    <article key={project.id} style={styles.card}>
                      <strong>{project.name}</strong>
                      <p style={styles.muted}>{project.summary}</p>
                      <span style={styles.muted}>{project.status.replaceAll("_", " ")}{project.lead_bot ? ` · Lead ${view.bots.find((bot) => bot.id === project.lead_bot)?.name ?? project.lead_bot}` : ""}</span>
                      <div style={{ display: "grid", gap: 4, marginTop: 8 }}>
                        {project.milestones.map((milestone) => (
                          <span key={milestone.id} style={styles.muted}>{milestone.done ? "✓" : "○"} {milestone.title}</span>
                        ))}
                      </div>
                      <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginTop: 10 }}>
                        <button
                          type="button"
                          disabled={busy}
                          style={styles.tab(false)}
                          onClick={() => onNavigate
                            ? navigateToWorkspace("kanban", "board", { projectId: project.id })
                            : void openProjectBoard(project.id)}
                        >
                          Open project in Board
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          style={styles.tab(false)}
                          onClick={() => navigateToWorkspace("projects", "projects", { projectId: project.id })}
                        >
                          Open in Projects
                        </button>
                      </div>
                    </article>
                  ))}
                </div>
              </div>
            )}

            {tab === "board" && (
              <div style={{ display: "grid", gap: 12 }}>
                <select
                  aria-label="Filter board by project"
                  value={boardProject}
                  disabled={busy}
                  onChange={(event) => void filterBoard(event.target.value)}
                  style={{ justifySelf: "start", minWidth: 220, padding: "8px 10px", borderRadius: 8, border: "1px solid rgba(127,127,127,0.3)" }}
                >
                  <option value="">All projects</option>
                  {view.projects.map((project) => <option key={project.id} value={project.id}>{project.name}</option>)}
                </select>
                <div style={{ display: "flex", gap: 8 }}>
                  <input
                    aria-label="New kanban card title"
                    value={cardTitle}
                    onChange={(event) => setCardTitle(event.target.value)}
                    onKeyDown={(event) => { if (event.key === "Enter") void createCard(); }}
                    placeholder="New kanban card"
                    style={{ flex: 1, padding: "8px 10px", borderRadius: 8, border: "1px solid rgba(127,127,127,0.3)" }}
                  />
                  <button type="button" style={styles.tab(true)} disabled={busy || !cardTitle.trim()} onClick={() => void createCard()}>
                    Add card
                  </button>
                </div>
                <div style={styles.grid}>
                {(board ?? view.board).columns.map((column) => {
                  const cards = (board ?? view.board).cards.filter((card) => card.column_id === column.id);
                  return (
                    <article key={column.id} style={styles.card}>
                      <strong>
                        {column.label} <span style={styles.muted}>{cards.length}</span>
                      </strong>
                      <div style={{ display: "grid", gap: 8, marginTop: 8 }}>
                        {cards.map((card) => {
                          const next = nextColumn(card.status);
                          return (
                            <div
                              key={card.id}
                              style={{ border: "1px solid rgba(127,127,127,0.2)", borderRadius: 8, padding: 8 }}
                            >
                              <div style={{ fontSize: 13 }}>{card.title}</div>
                              {card.description && <div style={{ ...styles.muted, marginTop: 4 }}>{card.description}</div>}
                              <div style={styles.muted}>
                                {card.priority}
                                {card.assignee ? ` · ${card.assignee}` : ""}
                              </div>
                              {next && (
                                <button
                                  type="button"
                                  style={{ ...styles.tab(false), marginTop: 6, fontSize: 11 }}
                                  onClick={() => void move(card.id, next)}
                                >
                                  Move to {next.replace("_", " ")}
                                </button>
                              )}
                            </div>
                          );
                        })}
                      </div>
                    </article>
                  );
                })}
                </div>
              </div>
            )}

            {tab === "rooms" && (
              <div style={{ display: "grid", gap: 12 }}>
                <div style={styles.grid}>
                  {view.rooms.map((entry) => {
                    const directTarget = entry.name.replace(/^direct-/, "");
                    const matchedBot = entry.category === "direct"
                      ? view.bots.find(
                          (b) =>
                            b.id === directTarget ||
                            b.profile_id === directTarget ||
                            directTarget.endsWith(`-${b.id}`) ||
                            b.name.toLowerCase() === directTarget.toLowerCase(),
                        )
                      : undefined;
                    const roomLabel = entry.category === "direct"
                      ? `Direct · ${matchedBot ? matchedBot.name : directTarget}`
                      : `#${entry.name}`;
                    return (
                    <article key={entry.name} style={{ ...styles.card, display: "grid", gap: 8 }}>
                      <strong>{roomLabel}</strong>
                      <span style={styles.muted}>{entry.category ?? "room"} · {entry.members} members · {entry.messages} messages{entry.category === "direct" ? " · 1:1" : ""}</span>
                      <span style={styles.muted}>{entry.purpose} · {entry.mode}</span>
                      <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                        <button type="button" style={styles.tab(room?.room.name === entry.name)} onClick={() => void openRoom(entry.name)}>Open chat</button>
                        <button type="button" style={styles.tab(false)} onClick={() => navigateToWorkspace("messages", "rooms", { roomName: entry.name })}>Open in Messages</button>
                      </div>
                    </article>
                    );
                  })}
                </div>
                {room && (() => {
                  const directTarget = (room.room.description ?? room.room.name).replace(/^direct-/, "");
                  const matchedBot = room.room.category === "direct"
                    ? view.bots.find(
                        (b) =>
                          b.id === directTarget ||
                          b.profile_id === directTarget ||
                          directTarget.endsWith(`-${b.id}`) ||
                          b.name.toLowerCase() === directTarget.toLowerCase(),
                      )
                    : undefined;
                  const activeRoomTitle = room.room.category === "direct"
                    ? `Direct · ${matchedBot ? matchedBot.name : directTarget}`
                    : `#${room.room.name}`;
                  return (
                  <article style={styles.card}>
                    <strong>{activeRoomTitle}</strong>
                    <div style={{ display: "grid", gap: 6, margin: "10px 0", maxHeight: 260, overflowY: "auto" }}>
                      {room.messages.map((message) => (
                        <p key={message.id} style={{ margin: 0, fontSize: 13 }}>
                          <strong>{message.sender}</strong>: {message.content}
                          <span style={{ ...styles.muted, marginLeft: 6 }}>{message.kind} · {new Date(message.at).toLocaleString()}</span>
                        </p>
                      ))}
                    </div>
                    <div style={{ display: "flex", gap: 8 }}>
                      <input
                        value={draft}
                        onChange={(event) => setDraft(event.target.value)}
                        placeholder={room.room.category === "direct" ? "Message this bot" : "Message the room"}
                        style={{ flex: 1, padding: "8px 10px", borderRadius: 8, border: "1px solid rgba(127,127,127,0.3)" }}
                      />
                      <button type="button" style={styles.tab(true)} onClick={() => void send()}>
                        Send
                      </button>
                    </div>
                  </article>
                  );
                })()}
              </div>
            )}
          </>
        )}
      </div>
    </section>
  );
}

function BotCard({ bot, onMessage }: { bot: Bot; onMessage: () => void }) {
  return (
    <article style={styles.card}>
      <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
        <strong>{bot.name}</strong>
        <span style={styles.muted}>{bot.status.replace("_", " ")}</span>
      </div>
      <p style={styles.muted}>{bot.title}</p>
      <div style={styles.bar}>
        <div
          style={{
            width: `${Math.min(100, bot.workload_percent)}%`,
            height: "100%",
            background: bot.workload_percent >= 100 ? "#b42318" : "#2f6feb",
          }}
        />
      </div>
      <div style={styles.muted}>
        {bot.active_cards} active · {bot.department_name}
      </div>
      <div style={{ display: "flex", gap: 8, marginTop: 8, flexWrap: "wrap" }}>
        <button type="button" style={styles.tab(false)} onClick={onMessage}>
          Open direct chat
        </button>
        {/*
          The employee is a bot profile, so its profile is one click away. The
          profile id is the exact handle; the name is the fallback for a roster
          that predates profiles.
        */}
        <Link
          to={`/bots/${encodeURIComponent(bot.profile_id ?? bot.name.toLowerCase())}`}
          style={{ ...styles.tab(false), textDecoration: "none" }}
        >
          Open bot profile
        </Link>
      </div>
    </article>
  );
}

export default CompanyWorkspacePanel;
