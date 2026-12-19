// Typed client for the multi-company workspace plugin surface.
//
// Every call is scoped by company in the path, so a caller cannot read across
// tenants by omission. The base defaults to the same-origin /api proxy the rest
// of the app uses.

import { apiUrl } from "./api-client";

const PLUGIN = "/api/plugins/phoenix.company.workspace/v1";

export interface CompanySummary {
  id: string;
  name: string;
  slug: string;
  archetype: string;
  status: string;
  bots: number;
  projects: number;
  cards: number;
  open_cards: number;
  rooms: number;
}

export interface Bot {
  id: string;
  /**
   * The bot profile this employee is.
   *
   * A company's employee is a bot profile, so this is the same bot the roster
   * shows and the Bots view lists - the same soul, the same capabilities, the
   * same history. It is absent only for a roster that predates bot profiles.
   */
  profile_id?: string | null;
  company_id: string;
  name: string;
  title: string;
  department_id: string;
  department_name: string;
  role_id: string;
  capabilities: string[];
  status: "available" | "working" | "in_review" | "offline";
  active_cards: number;
  workload_percent: number;
}

export interface Project {
  id: string;
  company_id: string;
  name: string;
  summary: string;
  status: "planned" | "active" | "at_risk" | "shipped" | "archived";
  lead_bot?: string;
  milestones: { id: string; title: string; done: boolean }[];
}

export interface KanbanCard {
  id: string;
  title: string;
  description?: string;
  status: string;
  column_id: string;
  priority: string;
  assignee?: string;
  project_id?: string;
  project_name?: string;
  dependencies: string[];
}

export interface KanbanBoard {
  id: string;
  name: string;
  columns: { id: string; label: string; hint: string; order: number }[];
  cards: KanbanCard[];
}

export interface BoardMetrics {
  total_cards: number;
  done_cards: number;
  in_progress_cards: number;
  blocked_cards: number;
  review_cards: number;
  completion_ratio: number;
  by_column: Record<string, number>;
}

export interface ChatMessage {
  id: string;
  sender: string;
  content: string;
  kind: string;
  at: string;
}

export interface CompanyRoom {
  company_id: string;
  room: { name: string; description?: string; members: string[]; category?: string | null };
  messages: ChatMessage[];
}

interface RoomSummary {
  name: string;
  purpose: string;
  mode: string;
  category?: string | null;
  members: number;
  messages: number;
}

export interface WorkspaceCompany {
  company_id: string;
  slug: string;
}

export type CompanyWorkspaceDestination = "projects" | "kanban" | "messages";
export type CompanyWorkspaceTab = "overview" | "bots" | "projects" | "board" | "rooms";

/** One-shot request that carries company context across the global workspace tabs. */
export interface CompanyWorkspaceOpenRequest {
  companyId: string;
  nonce: number;
  destination?: CompanyWorkspaceDestination;
  tab?: CompanyWorkspaceTab;
  projectId?: string;
  roomName?: string;
}

/** Navigation intent emitted by a company workspace surface. */
export interface CompanyWorkspaceNavigationRequest {
  companyId: string;
  destination: CompanyWorkspaceDestination;
  tab: CompanyWorkspaceTab;
  projectId?: string;
  roomName?: string;
}

export interface WorkspaceView {
  company: { company_id: string; name: string; slug: string; description: string };
  bots: Bot[];
  projects: Project[];
  board: KanbanBoard;
  metrics: BoardMetrics;
  rooms: RoomSummary[];
}

export interface CompanyAnalytics {
  board: BoardMetrics;
  cards_done: number;
  average_cycle_hours: number;
  wip_breaches: string[];
  automation_runs: number;
  workload: { bot_id: string; name: string; active_cards: number; capacity: number; percent: number }[];
  balance: number;
}

export interface ApiOptions {
  fetchImpl?: typeof fetch;
  base?: string;
}

async function call<T>(path: string, init: RequestInit, options: ApiOptions): Promise<T> {
  const fetchImpl = options.fetchImpl ?? fetch;
  const headers = new Headers(init.headers);
  if (!headers.has("content-type")) headers.set("content-type", "application/json");
  const response = await fetchImpl(apiUrl(path, options.base), { ...init, headers });
  if (!response.ok) {
    let detail: string | null = null;
    try {
      const body = (await response.json()) as { error?: string };
      detail = body.error ?? null;
    } catch {
      detail = null;
    }
    throw new Error(detail ?? `Workspace request failed (HTTP ${response.status})`);
  }
  return (await response.json()) as T;
}

const encode = (value: string) => encodeURIComponent(value);

export function createWorkspaceApi(options: ApiOptions = {}) {
  return {
    listCompanies: async (): Promise<CompanySummary[]> =>
      (await call<{ companies: CompanySummary[] }>(`${PLUGIN}/companies`, {}, options)).companies,

    seedDemo: async (): Promise<{ created: number }> =>
      call(`${PLUGIN}/companies/seed`, { method: "POST" }, options),

    createCompany: async (input: {
      name: string;
      blueprint: string;
      tagline?: string;
    }): Promise<{ company: WorkspaceCompany }> =>
      call(`${PLUGIN}/companies`, { method: "POST", body: JSON.stringify(input) }, options),

    updateCompany: async (
      company: string,
      input: { name?: string; description?: string; autonomy_tier?: string },
    ): Promise<{ company: WorkspaceCompany }> =>
      call(
        `${PLUGIN}/companies/${encode(company)}`,
        { method: "PUT", body: JSON.stringify(input) },
        options,
      ),

    deleteCompany: async (company: string): Promise<{ deleted: boolean; company: string }> =>
      call(
        `${PLUGIN}/companies/${encode(company)}`,
        { method: "DELETE" },
        options,
      ),

    workspace: async (company: string): Promise<WorkspaceView> =>
      call(`${PLUGIN}/companies/${encode(company)}/workspace`, {}, options),

    bots: async (company: string): Promise<Bot[]> =>
      (await call<{ bots: Bot[] }>(`${PLUGIN}/companies/${encode(company)}/bots`, {}, options)).bots,

    projects: async (company: string): Promise<Project[]> =>
      (
        await call<{ projects: Project[] }>(
          `${PLUGIN}/companies/${encode(company)}/projects`,
          {},
          options,
        )
      ).projects,

    createProject: async (
      company: string,
      input: { name: string; summary?: string; lead_bot?: string },
    ): Promise<Project> =>
      (
        await call<{ project: Project }>(
          `${PLUGIN}/companies/${encode(company)}/projects`,
          { method: "POST", body: JSON.stringify(input) },
          options,
        )
      ).project,

    board: async (
      company: string,
      project?: string,
    ): Promise<{ board: KanbanBoard; metrics: BoardMetrics }> => {
      const query = project ? `?project=${encode(project)}` : "";
      return call(`${PLUGIN}/companies/${encode(company)}/board${query}`, {}, options);
    },

    createCard: async (
      company: string,
      input: {
        title: string;
        description?: string;
        status?: string;
        project_id?: string;
        assignee?: string;
        priority?: string;
      },
    ): Promise<KanbanCard> =>
      (
        await call<{ card: KanbanCard }>(
          `${PLUGIN}/companies/${encode(company)}/cards`,
          { method: "POST", body: JSON.stringify(input) },
          options,
        )
      ).card,

    moveCard: async (company: string, card: string, status: string): Promise<KanbanCard> =>
      (
        await call<{ card: KanbanCard }>(
          `${PLUGIN}/companies/${encode(company)}/cards/${encode(card)}/move`,
          { method: "POST", body: JSON.stringify({ status }) },
          options,
        )
      ).card,

    rooms: async (company: string): Promise<CompanyRoom[]> =>
      (await call<{ rooms: CompanyRoom[] }>(`${PLUGIN}/companies/${encode(company)}/rooms`, {}, options)).rooms,

    readRoom: async (company: string, room: string): Promise<CompanyRoom> =>
      call(`${PLUGIN}/companies/${encode(company)}/rooms/${encode(room)}`, {}, options),

    directRoom: async (company: string, bot: string): Promise<CompanyRoom> =>
      (await call<{ room: CompanyRoom }>(
        `${PLUGIN}/companies/${encode(company)}/direct/${encode(bot)}`,
        { method: "POST", body: "{}" },
        options,
      )).room,

    postMessage: async (company: string, room: string, content: string, sender?: string) =>
      call(
        `${PLUGIN}/companies/${encode(company)}/rooms/${encode(room)}/messages`,
        { method: "POST", body: JSON.stringify({ content, sender }) },
        options,
      ),

    analytics: async (company: string): Promise<CompanyAnalytics> =>
      call(`${PLUGIN}/companies/${encode(company)}/analytics`, {}, options),

    dashboard: async (): Promise<{ companies: CompanySummary[]; totals: Record<string, number> }> =>
      call(`${PLUGIN}/dashboard`, {}, options),
  };
}

export type WorkspaceApi = ReturnType<typeof createWorkspaceApi>;
