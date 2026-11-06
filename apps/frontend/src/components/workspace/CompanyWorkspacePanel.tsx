import { useCallback, useEffect, useMemo, useState } from "react";

import {
  createWorkspaceApi,
  type Bot,
  type CompanyAnalytics,
  type CompanyRoom,
  type CompanySummary,
  type WorkspaceApi,
  type WorkspaceView,
} from "../../lib/workspace-api";

type Tab = "bots" | "projects" | "board" | "rooms";

const TABS: { id: Tab; label: string }[] = [
  { id: "bots", label: "Bots" },
  { id: "projects", label: "Projects" },
  { id: "board", label: "Board" },
  { id: "rooms", label: "Messages" },
];

const styles = {
  root: { display: "flex", gap: 24, alignItems: "flex-start", minHeight: 420 } as const,
  list: { width: 260, flex: "0 0 260px", display: "grid", gap: 8 } as const,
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
};

export function CompanyWorkspacePanel({ api }: { api?: WorkspaceApi }) {
  const client = useMemo(() => api ?? createWorkspaceApi(), [api]);
  const [companies, setCompanies] = useState<CompanySummary[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [view, setView] = useState<WorkspaceView | null>(null);
  const [analytics, setAnalytics] = useState<CompanyAnalytics | null>(null);
  const [room, setRoom] = useState<CompanyRoom | null>(null);
  const [draft, setDraft] = useState("");
  const [companyName, setCompanyName] = useState("");
  const [blueprint, setBlueprint] = useState("software_agency");
  const [tagline, setTagline] = useState("");
  const [projectName, setProjectName] = useState("");
  const [cardTitle, setCardTitle] = useState("");
  const [tab, setTab] = useState<Tab>("bots");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    setBusy(true);
    try {
      const rows = await client.listCompanies();
      setCompanies(rows);
      setError(null);
      return rows;
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not load companies.");
      return [];
    } finally {
      setBusy(false);
    }
  }, [client]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const open = useCallback(
    async (company: string) => {
      setSelected(company);
      setBusy(true);
      try {
        const [nextView, nextAnalytics] = await Promise.all([
          client.workspace(company),
          client.analytics(company),
        ]);
        setView(nextView);
        setAnalytics(nextAnalytics);
        setRoom(null);
        setError(null);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : "Could not load the workspace.");
      } finally {
        setBusy(false);
      }
    },
    [client],
  );

  useEffect(() => {
    if (!selected && companies[0]) void open(companies[0].slug);
  }, [companies, open, selected]);

  const seed = useCallback(async () => {
    setBusy(true);
    try {
      await client.seedDemo();
      const rows = await refresh();
      const first = rows[0];
      if (first) await open(first.slug);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Seeding failed.");
    } finally {
      setBusy(false);
    }
  }, [client, open, refresh]);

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
      if (created) await open(created.slug);
      else setError("Company was created, but it was not returned by the refreshed list.");
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not create the company.");
    } finally {
      setBusy(false);
    }
  }, [blueprint, client, companyName, open, refresh, tagline]);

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
        setView(await client.workspace(selected));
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
      setView(await client.workspace(selected));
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
      await client.createCard(selected, { title: cardTitle.trim() });
      setCardTitle("");
      const [nextView, nextAnalytics] = await Promise.all([
        client.workspace(selected),
        client.analytics(selected),
      ]);
      setView(nextView);
      setAnalytics(nextAnalytics);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not create the kanban card.");
    } finally {
      setBusy(false);
    }
  }, [cardTitle, client, selected]);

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
        setView(await client.workspace(selected));
        setAnalytics(await client.analytics(selected));
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : "Could not move the card.");
      }
    },
    [client, selected],
  );

  const nextColumn = (status: string): string | null => {
    const columns = view?.board.columns ?? [];
    const index = columns.findIndex((column) => column.id === status);
    if (index < 0 || index + 1 >= columns.length) return null;
    return columns[index + 1].id;
  };

  return (
    <section style={styles.root}>
      <aside style={styles.list}>
        <header style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <strong>Companies</strong>
          <button type="button" onClick={() => void seed()} disabled={busy} style={styles.tab(false)}>
            Seed demo
          </button>
        </header>
        <div style={{ display: "grid", gap: 6, padding: 10, border: "1px solid rgba(127,127,127,0.25)", borderRadius: 10 }}>
          <strong style={{ fontSize: 12 }}>Create a company</strong>
          <input
            aria-label="Company name"
            value={companyName}
            onChange={(event) => setCompanyName(event.target.value)}
            placeholder="Company name"
            style={{ padding: "7px 9px", borderRadius: 7, border: "1px solid rgba(127,127,127,0.3)" }}
          />
          <select
            aria-label="Company blueprint"
            value={blueprint}
            onChange={(event) => setBlueprint(event.target.value)}
            style={{ padding: "7px 9px", borderRadius: 7, border: "1px solid rgba(127,127,127,0.3)" }}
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
            style={{ padding: "7px 9px", borderRadius: 7, border: "1px solid rgba(127,127,127,0.3)" }}
          />
          <button type="button" onClick={() => void createCompany()} disabled={busy || !companyName.trim()} style={styles.tab(true)}>
            Create company
          </button>
        </div>
        {companies.length === 0 && <p style={styles.muted}>No companies yet.</p>}
        {companies.map((company) => (
          <button
            key={company.id}
            type="button"
            style={styles.row(selected === company.slug)}
            onClick={() => void open(company.slug)}
          >
            <span>{company.name}</span>
            <span style={styles.muted}>
              {company.bots} bots · {company.open_cards} open
            </span>
          </button>
        ))}
      </aside>

      <div style={styles.panel}>
        {error && (
          <p role="alert" style={{ color: "#b42318", fontSize: 13 }}>
            {error}
          </p>
        )}
        {!view && <p style={styles.muted}>Select a company to open its workspace.</p>}
        {view && (
          <>
            <header style={{ display: "grid", gap: 4 }}>
              <h3 style={{ margin: 0 }}>{view.company.name}</h3>
              <span style={styles.muted}>{view.company.description}</span>
              <div style={{ display: "flex", gap: 16, fontSize: 13, flexWrap: "wrap" }}>
                <span>{view.metrics.total_cards} cards</span>
                <span>{view.metrics.done_cards} done</span>
                <span>{view.metrics.completion_ratio.toFixed(0)}% complete</span>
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
                      <span style={styles.muted}>{project.status.replace("_", " ")}</span>
                    </article>
                  ))}
                </div>
              </div>
            )}

            {tab === "board" && (
              <div style={{ display: "grid", gap: 12 }}>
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
                {view.board.columns.map((column) => {
                  const cards = view.board.cards.filter((card) => card.column_id === column.id);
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
                  {view.rooms.map((entry) => (
                    <button
                      key={entry.name}
                      type="button"
                      style={styles.row(room?.room.name === entry.name)}
                      onClick={() => void openRoom(entry.name)}
                    >
                      <span>#{entry.name}</span>
                      <span style={styles.muted}>{entry.messages} messages</span>
                      {entry.category === "direct" && <span style={styles.muted}>1:1</span>}
                    </button>
                  ))}
                </div>
                {room && (
                  <article style={styles.card}>
                    <strong>{room.room.category === "direct" ? `Direct · ${room.room.description ?? room.room.name}` : `#${room.room.name}`}</strong>
                    <div style={{ display: "grid", gap: 6, margin: "10px 0", maxHeight: 260, overflowY: "auto" }}>
                      {room.messages.map((message) => (
                        <p key={message.id} style={{ margin: 0, fontSize: 13 }}>
                          <strong>{message.sender}</strong>: {message.content}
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
                )}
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
      <button type="button" style={{ ...styles.tab(false), marginTop: 8 }} onClick={onMessage}>
        Open direct chat
      </button>
    </article>
  );
}

export default CompanyWorkspacePanel;
