"use client";

/**
 * CompanySection - the operator's command center for autonomous organizations.
 *
 * The page is a portfolio first: a searchable company list, a summary strip and
 * one company hub at a time. The hub keeps a stable tab contract
 * (Overview · Workforce · Projects · Board · Messages · Settings) so every
 * capability the section grew over time has one predictable home instead of
 * competing for the same long scroll.
 *
 * The honesty rules this section enforces:
 *   - loading, empty and unavailable are three distinct states;
 *   - a subsystem that could not be read renders its reason and a Retry,
 *     never as an empty list;
 *   - health, spend and tick cost render as "not measured" when the server sent
 *     no measurement, never as 0;
 *   - a disabled loop renders as disabled with the reason, not as idle.
 */

import {
  Archive,
  Bot,
  Building2,
  ChevronLeft,
  ExternalLink,
  GitBranch,
  LayoutGrid,
  Loader2,
  MessageSquareText,
  Plus,
  RefreshCw,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CompanyDirectoryCard } from "@/components/common/CompanyDirectoryCard";
import { ProjectOptionItems } from "@/components/common/EntityOptionItems";
import { CompanyBoardPanel } from "@/components/companies/CompanyBoardPanel";
import { CompanyMessagesPanel } from "@/components/companies/CompanyMessagesPanel";
import { CompanyOverviewPanel } from "@/components/companies/CompanyOverviewPanel";
import { CompanySettingsPanel } from "@/components/companies/CompanySettingsPanel";
import { CompanySummaryStrip, type SummaryFact } from "@/components/companies/CompanySummaryStrip";
import {
  ActionButton,
  Chip,
  CompanyCard,
  CompanyReadState,
  focusRing,
  MeasuredCount,
  StateDot,
  Tile,
} from "@/components/companies/company-state";
import { CompanyTabPanel, CompanyTabs } from "@/components/companies/company-tabs";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import Link from "@/components/Link";
import { MasterDetail } from "@/components/patterns/MasterDetail";
import { PageHeader } from "@/components/patterns/PageHeader";
import { PageTabs } from "@/components/patterns/PageTabs";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Btn, EmptyState, ErrorBox, Field, inputCls, Notice } from "@/components/ui";
import { CompanyWorkspacePanel } from "@/components/workspace/CompanyWorkspacePanel";
import { optStr } from "@/lib/api-envelope";
import type { CompanySummary, Employment, Overview } from "@/lib/company";
import * as api from "@/lib/company";
import { companyOsEntry } from "@/lib/company-directory";
import { listProjects, type Project } from "@/lib/projects";
import { serverReason } from "@/lib/server-reasons";
import type {
  CompanyWorkspaceDestination,
  CompanyWorkspaceNavigationRequest,
  CompanyWorkspaceOpenRequest,
  CompanyWorkspaceTab,
} from "@/lib/workspace-api";
import { botDetailUrl } from "@/lib/workspace-view";
import type { BotProfile } from "@/types/bots";

/** The hub's stable tab contract. */
export type CompanyPanel =
  "overview" | "workforce" | "projects" | "board" | "messages" | "settings";

/** The panel ids the old eight-panel contract accepted from deep links. */
type RequestPanel =
  "overview" | "workforce" | "work" | "projects" | "groups" | "budget" | "loop" | "approvals";

const PANELS: Array<{ id: CompanyPanel; label: string }> = [
  { id: "overview", label: "Overview" },
  { id: "workforce", label: "Workforce" },
  { id: "projects", label: "Projects" },
  { id: "board", label: "Board" },
  { id: "messages", label: "Messages" },
  { id: "settings", label: "Settings" },
];

/**
 * A deep link from the old panel contract lands on the tab that now owns it.
 * Every old destination keeps an answer; none is silently dropped.
 */
function tabForRequest(panel?: RequestPanel): CompanyPanel {
  switch (panel) {
    case "work":
      return "board";
    case "groups":
      return "messages";
    case "budget":
    case "loop":
      return "settings";
    case "approvals":
      return "board";
    case "workforce":
    case "projects":
    case "overview":
      return panel;
    default:
      return "overview";
  }
}

function reasonOf(err: unknown): string {
  // `serverReason` strips the "Request failed (HTTP 404). " wrapper the API
  // client adds and keeps the Gateway's own sentence; anything without a
  // message falls back to the standing "no reason" text rather than the
  // generic "Something went wrong.".
  const reason = serverReason(err);
  return reason.trim() ? reason : "The Gateway gave no reason.";
}

interface Summary {
  companyId: string;
  data: Overview;
}

interface SummaryFailure {
  companyId: string;
  reason: string;
}

export function CompanySection(props: {
  /** Open a linked project's full read (the Projects view's drill-down). */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
  /** Open a linked project's board in the Kanban view, filtered to it. */
  onOpenProjectBoard?: ((projectId: string) => void) | undefined;
  /** Open a company's server-named group room in the Messages view. */
  onOpenRoom?: ((roomName: string) => void) | undefined;
  /** Open a real company employee bot in the shared Bots workspace. */
  onOpenEmployeeBot?: (handle: string) => void;
  /** Canonical Bots profiles available for company assignment. */
  bots?: BotProfile[] | undefined;
  botsLoading?: boolean | undefined;
  botsError?: string | null | undefined;
  onOpenBots?: (() => void) | undefined;
  /**
   * One-shot request from another surface (a project card's company badge, the
   * project hub's company panel) to select ONE company here.
   *
   * The selection is local state that otherwise defaults to the first company,
   * so a bare view switch would land on someone else's portfolio and the
   * operator would have to find the right row by hand.
   */
  openCompanyRequest?: { companyId: string; nonce: number; panel?: RequestPanel } | null;
  /** Acknowledge the request above, so it cannot re-fire on the next mount. */
  onOpenCompanyRequestHandled?: () => void;
  /** Open this company's projects, board, or messages in the top workspace navigation. */
  onOpenCompanyWorkspace?: (request: CompanyWorkspaceNavigationRequest) => void;
}) {
  const { openCompanyRequest, onOpenCompanyRequestHandled } = props;
  const [companies, setCompanies] = useState<CompanySummary[]>([]);
  const [listError, setListError] = useState<string | null>(null);
  const [loadingList, setLoadingList] = useState(true);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [panel, setPanel] = useState<CompanyPanel>("overview");
  const [query, setQuery] = useState("");
  const [directory, setDirectory] = useState<"workspaces" | "company-os">("workspaces");
  // The two registries are independent: Company OS is the canonical one used
  // by projects and the New Project picker, while the workspaces plugin keeps
  // its own alpha directory. If the workspaces registry is empty and the
  // canonical one has companies, open the populated directory automatically -
  // but never override a directory the operator chose by hand.
  const [directoryChosen, setDirectoryChosen] = useState(false);
  const [workspaceRegistryEmpty, setWorkspaceRegistryEmpty] = useState(false);
  const [listTab, setListTab] = useState<"portfolio" | "new">("portfolio");
  /**
   * Why the last company request was not applied, or null.
   *
   * Requesting a company this registry does not list is a real answer (it was
   * deleted, or the list is stale), and silently keeping the previous
   * selection would present a different company as the one that was asked for.
   */
  const [requestError, setRequestError] = useState<string | null>(null);
  const [archiveOpen, setArchiveOpen] = useState(false);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [summaryFailure, setSummaryFailure] = useState<SummaryFailure | null>(null);
  const [summaryLoading, setSummaryLoading] = useState(false);
  const summarySeq = useRef(0);

  const loadList = useCallback(async () => {
    setLoadingList(true);
    setListError(null);
    try {
      const rows = await api.listCompanies();
      setCompanies(rows);
      // Below `lg` the detail replaces the list, so auto-opening the first
      // company would hide the portfolio the operator just landed on.
      const wide =
        typeof window !== "undefined" && window.matchMedia("(min-width: 1024px)").matches;
      setSelectedId((previous) => previous ?? (wide ? (rows[0]?.company_id ?? null) : null));
    } catch (e) {
      setListError(reasonOf(e));
    } finally {
      setLoadingList(false);
    }
  }, []);

  useInitialLoad(loadList);

  // An empty workspaces registry is not an empty company portfolio. When the
  // canonical registry has rows, fall back to it so the operator sees the real
  // companies instead of a false "No companies yet" empty state. Adjusting
  // during render (React's derived-state pattern) avoids an extra commit.
  const onWorkspaceCompaniesLoaded = useCallback((count: number) => {
    setWorkspaceRegistryEmpty(count === 0);
  }, []);

  if (
    !directoryChosen &&
    workspaceRegistryEmpty &&
    companies.length > 0 &&
    directory !== "company-os"
  ) {
    setDirectory("company-os");
  }

  /**
   * Select the company another surface asked for, then acknowledge it.
   *
   * The nonce makes it an event and the acknowledgement stops it re-firing on
   * the next mount. A request this registry does not carry is reported rather
   * than quietly ignored: the previous selection is not what was asked for and
   * must not be presented as it.
   *
   * Resolved during render (React's derived-state pattern); the parent's
   * acknowledgement runs after commit, where calling its setter is legal.
   */
  const request = openCompanyRequest;
  const requestKey = request ? `${request.nonce}:${request.companyId}` : null;
  const [handledRequestKey, setHandledRequestKey] = useState<string | null>(null);
  if (request && requestKey && !loadingList && handledRequestKey !== requestKey) {
    // A deep link carries a core Company OS id. The view defaults to the
    // workspace-plugin directory, whose ids do not match, so switch first and
    // resolve on the next pass.
    if (directory === "workspaces") {
      setDirectory("company-os");
    } else {
      if (companies.some((company) => company.company_id === request.companyId)) {
        setSelectedId(request.companyId);
        setPanel(tabForRequest(request.panel));
        setRequestError(null);
      } else {
        setRequestError(
          `This installation's company list does not contain ${request.companyId}, so it was not opened.`,
        );
      }
      setHandledRequestKey(requestKey);
    }
  }

  useEffect(() => {
    if (handledRequestKey === null) return;
    onOpenCompanyRequestHandled?.();
  }, [handledRequestKey, onOpenCompanyRequestHandled]);

  const loadSummary = useCallback(async (companyId: string) => {
    const token = ++summarySeq.current;
    setSummaryLoading(true);
    setSummaryFailure(null);
    try {
      const data = await api.getCompany(companyId);
      if (summarySeq.current === token) setSummary({ companyId, data });
    } catch (e) {
      if (summarySeq.current === token) {
        setSummary(null);
        setSummaryFailure({ companyId, reason: reasonOf(e) });
      }
    } finally {
      if (summarySeq.current === token) setSummaryLoading(false);
    }
  }, []);

  // A new selection invalidates the previous company's read. Adjusting during
  // render clears it before commit; the read itself stays an external sync.
  const [summaryFor, setSummaryFor] = useState(selectedId);
  if (selectedId !== summaryFor) {
    setSummaryFor(selectedId);
    setSummary(null);
    setSummaryFailure(null);
    setSummaryLoading(false);
  }

  useEffect(() => {
    if (!selectedId) {
      summarySeq.current += 1;
      return;
    }
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await loadSummary(selectedId);
    })();
  }, [selectedId, loadSummary]);

  const data = selectedId && summary?.companyId === selectedId ? summary.data : null;
  const detailError =
    selectedId && summaryFailure?.companyId === selectedId ? summaryFailure.reason : null;
  // A refresh keeps the current hub visible; only a selection with no read at
  // all shows the skeleton. Otherwise every promote/save would blank the tab.
  const detailLoading = Boolean(selectedId) && !data && !detailError;

  const reloadDetail = useCallback(async () => {
    if (selectedId) await loadSummary(selectedId);
  }, [loadSummary, selectedId]);

  const refreshAll = useCallback(async () => {
    await Promise.all([reloadDetail(), loadList()]);
  }, [loadList, reloadDetail]);

  const selectedCompany = companies.find((company) => company.company_id === selectedId) ?? null;

  const filtered = useMemo(() => {
    const term = query.trim().toLowerCase();
    if (!term) return companies;
    return companies.filter((company) =>
      [
        company.name,
        company.company_id,
        company.archetype,
        company.state,
        company.charter?.mission ?? "",
      ].some((value) => value.toLowerCase().includes(term)),
    );
  }, [companies, query]);

  const summaryFacts: SummaryFact[] = [
    { label: "Companies", value: loadingList || listError ? null : companies.length },
    { label: "Active employees", value: data?.metrics.active_headcount ?? null },
    { label: "Projects", value: data?.metrics.project_count ?? null },
    {
      label: "Board tasks",
      value: data?.work.reachable ? (data.work.total_items ?? null) : null,
    },
  ];

  const openWorkspace = (
    companyId: string,
    destination: CompanyWorkspaceDestination,
    tab: CompanyWorkspaceTab,
  ) => {
    if (props.onOpenCompanyWorkspace) {
      props.onOpenCompanyWorkspace({ companyId, destination, tab });
      return;
    }
    setPanel(
      destination === "kanban" ? "board" : destination === "messages" ? "messages" : "projects",
    );
  };

  /**
   * Show the new-company form in the list pane.
   *
   * Below `lg` the detail replaces the list, so the selection is cleared first;
   * otherwise the operator would click "New company" and see nothing.
   */
  const openCreate = () => {
    setListTab("new");
    const wide = typeof window !== "undefined" && window.matchMedia("(min-width: 1024px)").matches;
    if (!wide) setSelectedId(null);
  };

  if (directory === "workspaces") {
    return (
      <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
        <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
          <PageHeader
            title="Companies"
            description="Company workspaces with bots, projects, kanban boards, group rooms and direct chats."
            actions={
              <ActionButton
                onClick={() => {
                  setDirectoryChosen(true);
                  setDirectory("company-os");
                }}
              >
                Company OS
              </ActionButton>
            }
          />
          <CompanyWorkspacePanel
            openCompanyRequest={props.openCompanyRequest}
            onOpenCompanyRequestHandled={props.onOpenCompanyRequestHandled}
            onNavigate={props.onOpenCompanyWorkspace}
            onCompaniesLoaded={onWorkspaceCompaniesLoaded}
          />
        </div>
      </div>
    );
  }

  const backControl = (
    <button
      type="button"
      onClick={() => setSelectedId(null)}
      className={`inline-flex w-fit items-center gap-1 rounded-lg border border-agent-line-subtle px-2 py-1 text-xs font-semibold text-agent-ink-secondary transition-colors dur-fast hover:bg-agent-surface-raised hover:text-agent-ink-primary lg:hidden ${focusRing}`}
    >
      <ChevronLeft aria-hidden="true" className="size-3.5" /> All companies
    </button>
  );

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Companies"
          description="Autonomous organizations with their own charter, workforce, projects, board and perpetual loop."
          actions={
            <>
              <ActionButton
                onClick={() => {
                  setDirectoryChosen(true);
                  setDirectory("workspaces");
                }}
              >
                Company workspaces
              </ActionButton>
              <ActionButton
                onClick={() => void refreshAll()}
                disabled={loadingList || summaryLoading}
              >
                <RefreshCw aria-hidden="true" className="size-3.5" /> Refresh
              </ActionButton>
              <ActionButton tone="primary" onClick={openCreate}>
                <Plus aria-hidden="true" className="size-3.5" /> New company
              </ActionButton>
            </>
          }
        />

        <CompanySummaryStrip facts={summaryFacts} />

        {/*
          A company another surface asked for that this registry does not carry
          is a real answer, not a no-op: silently keeping the previous selection
          would present some other portfolio as the one that was requested.
        */}
        {requestError ? <Notice message={requestError} tone="warn" /> : null}

        <MasterDetail
          listLabel="Companies"
          listWidth={340}
          list={
            <div className="space-y-3">
              <PageTabs
                aria-label="Company directory views"
                variant="segmented"
                value={listTab}
                onChange={(id) => setListTab(id === "new" ? "new" : "portfolio")}
                items={[
                  {
                    id: "portfolio",
                    label: "Portfolio",
                    count: loadingList || listError ? null : companies.length,
                  },
                  { id: "new", label: "New company" },
                ]}
              />
              <CompanyTabPanel label="Portfolio" active={listTab === "portfolio"}>
                <Field label="Search companies" hint="Name, id, archetype or state.">
                  <input
                    type="search"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    placeholder="Filter the portfolio…"
                    className={inputCls}
                  />
                </Field>
                {query ? (
                  <div className="flex items-center justify-between gap-2">
                    <p className="text-xs text-agent-ink-tertiary">
                      {filtered.length} of {companies.length} companies
                    </p>
                    <button
                      type="button"
                      onClick={() => setQuery("")}
                      className={`rounded-lg px-2 py-1 text-xs font-semibold text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary ${focusRing}`}
                    >
                      Clear
                    </button>
                  </div>
                ) : null}
                <CompanyReadState
                  what="the company list"
                  loading={loadingList}
                  error={listError}
                  onRetry={() => void loadList()}
                  empty={
                    companies.length === 0 ? (
                      <EmptyState
                        title="No companies yet"
                        hint="Create a company to propose its org chart, then assign Phoenix bot profiles and open a board you can run."
                      />
                    ) : null
                  }
                >
                  {filtered.length === 0 ? (
                    <EmptyState
                      title="No companies match"
                      hint="The portfolio is not empty; the search is just narrower than it."
                      action={
                        <Btn variant="ghost" onClick={() => setQuery("")}>
                          Clear search
                        </Btn>
                      }
                    />
                  ) : (
                    <ul className="space-y-1.5" aria-label="Company portfolio">
                      {filtered.map((company) => {
                        const active = company.company_id === selectedId;
                        const headcount = active && data ? (data.metrics.headcount ?? null) : null;
                        return (
                          <li key={company.company_id} aria-current={active ? "true" : undefined}>
                            <CompanyDirectoryCard
                              entry={companyOsEntry(company)}
                              active={active}
                              onSelect={() => {
                                setSelectedId(company.company_id);
                                setPanel("overview");
                              }}
                              icon={<Building2 aria-hidden="true" className="size-3.5" />}
                              meta={
                                <span className="mt-1 flex flex-wrap items-center gap-2 text-xs text-agent-ink-tertiary">
                                  <span className="inline-flex items-center gap-1">
                                    <StateDot state={company.state} />
                                    <MeasuredCount value={headcount} noun="people" size="sm" />
                                  </span>
                                  <span aria-hidden="true">·</span>
                                  <span>
                                    {company.charter?.mission ? "charter set" : "no charter"}
                                  </span>
                                </span>
                              }
                            />
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </CompanyReadState>
              </CompanyTabPanel>
              <CompanyTabPanel label="New company" active={listTab === "new"}>
                {listTab === "new" ? (
                  <NewCompanyForm
                    onCreated={async () => {
                      setListTab("portfolio");
                      await loadList();
                    }}
                  />
                ) : null}
              </CompanyTabPanel>
            </div>
          }
          detail={
            selectedId && selectedCompany ? (
              <div className="space-y-3">
                {backControl}
                <CompanyHub
                  company={selectedCompany}
                  data={data}
                  loading={detailLoading}
                  error={detailError}
                  panel={panel}
                  onPanelChange={setPanel}
                  onReload={reloadDetail}
                  onRefresh={refreshAll}
                  onDeleted={() => {
                    setSelectedId(null);
                    setPanel("overview");
                    void loadList();
                  }}
                  onOpenWorkspace={(destination, tab) =>
                    openWorkspace(selectedCompany.company_id, destination, tab)
                  }
                  archiveOpen={archiveOpen}
                  onArchiveOpenChange={setArchiveOpen}
                  onOpenProjectDetails={props.onOpenProjectDetails}
                  onOpenProjectBoard={props.onOpenProjectBoard}
                  onOpenRoom={props.onOpenRoom}
                  onOpenEmployeeBot={props.onOpenEmployeeBot}
                  bots={props.bots}
                  botsLoading={props.botsLoading}
                  botsError={props.botsError}
                  onOpenBots={props.onOpenBots}
                />
              </div>
            ) : null
          }
          empty={
            <EmptyState
              title="No company selected"
              hint="Choose a company from the portfolio to open its command center."
            />
          }
        />
      </div>
    </div>
  );
}

/** Company-scoped content hosted under the app's top-level Projects/Board/Messages navigation. */
export function CompanyWorkspaceRoute({
  request,
  onRequestHandled,
  onNavigate,
}: {
  request: CompanyWorkspaceOpenRequest | null;
  onRequestHandled: () => void;
  onNavigate: (request: CompanyWorkspaceNavigationRequest) => void;
}) {
  const labels: Record<CompanyWorkspaceDestination, { title: string; hint: string }> = {
    projects: { title: "Projects", hint: "Projects in the selected company workspace." },
    kanban: {
      title: "Board",
      hint: "Company kanban board, filtered to the selected project when requested.",
    },
    messages: { title: "Messages", hint: "Company group rooms and private bot conversations." },
  };
  const page = request?.destination ? labels[request.destination] : labels.projects;
  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto px-4 sm:px-6 py-5 w-full">
      <div className="max-w-6xl mx-auto space-y-4">
        <h2 className="text-base font-semibold tracking-tight">{page.title}</h2>
        <p className="text-xs text-agent-ink-tertiary">{page.hint}</p>
        <CompanyWorkspacePanel
          openCompanyRequest={request}
          onOpenCompanyRequestHandled={onRequestHandled}
          onNavigate={onNavigate}
        />
      </div>
    </div>
  );
}

/**
 * The selected company's hub: header, tab contract, and the tab body.
 *
 * The header stays readable from the list summary even when the detail read
 * fails, so a failure never blanks the company - it renders the reason and
 * Retry inside the tab body instead.
 */
function CompanyHub({
  company,
  data,
  loading,
  error,
  panel,
  onPanelChange,
  onReload,
  onRefresh,
  onDeleted,
  onOpenWorkspace,
  archiveOpen,
  onArchiveOpenChange,
  onOpenProjectDetails,
  onOpenProjectBoard,
  onOpenRoom,
  onOpenEmployeeBot,
  bots,
  botsLoading,
  botsError,
  onOpenBots,
}: {
  company: CompanySummary;
  data: Overview | null;
  loading: boolean;
  error: string | null;
  panel: CompanyPanel;
  onPanelChange: (panel: CompanyPanel) => void;
  onReload: () => Promise<void>;
  onRefresh: () => Promise<void>;
  onDeleted: () => void;
  onOpenWorkspace: (destination: CompanyWorkspaceDestination, tab: CompanyWorkspaceTab) => void;
  archiveOpen: boolean;
  onArchiveOpenChange: (open: boolean) => void;
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
  onOpenProjectBoard?: ((projectId: string) => void) | undefined;
  onOpenRoom?: ((roomName: string) => void) | undefined;
  onOpenEmployeeBot?: ((handle: string) => void) | undefined;
  bots?: BotProfile[] | undefined;
  botsLoading?: boolean | undefined;
  botsError?: string | null | undefined;
  onOpenBots?: (() => void) | undefined;
}) {
  const companyId = company.company_id;

  const archiveCompany = async () => {
    // The canonical route stamps `archived_at` and disables the loop; a
    // generic state patch would leave both behind while saying "archived".
    await api.archiveCompany(companyId);
    onArchiveOpenChange(false);
    await onRefresh();
  };

  const tabLabel = PANELS.find((entry) => entry.id === panel)?.label ?? "Company";

  return (
    <div className="space-y-3">
      <section
        aria-label="Company hub"
        className="space-y-3 rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4"
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <p className="text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
              Company hub
            </p>
            <h2 className="mt-0.5 truncate text-lg font-semibold text-agent-ink-primary">
              {company.name || companyId}
            </h2>
            <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
              <Chip
                tone={
                  company.state === "active"
                    ? "online"
                    : company.state === "paused"
                      ? "paused"
                      : "neutral"
                }
              >
                <StateDot state={company.state} />
                {company.state || "unknown state"}
              </Chip>
              <Chip>{company.charter?.mission ? "charter set" : "no charter"}</Chip>
              <Chip>
                {data ? (
                  <MeasuredCount value={data.metrics.headcount ?? null} noun="people" size="sm" />
                ) : (
                  "headcount not reported"
                )}
              </Chip>
              <Chip>
                {data
                  ? `budget ${data.cost.budget_daily_usd === null ? "not set" : api.usd(data.cost.budget_daily_usd)}`
                  : "budget not reported"}
              </Chip>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <ActionButton onClick={() => onOpenWorkspace("kanban", "board")}>
              <LayoutGrid aria-hidden="true" className="size-3.5" /> Board
            </ActionButton>
            <ActionButton onClick={() => onOpenWorkspace("messages", "rooms")}>
              <MessageSquareText aria-hidden="true" className="size-3.5" /> Messages
            </ActionButton>
            <ActionButton onClick={() => onOpenWorkspace("projects", "projects")}>
              <GitBranch aria-hidden="true" className="size-3.5" /> Projects
            </ActionButton>
            <ActionButton onClick={() => void onRefresh()} disabled={loading}>
              <RefreshCw aria-hidden="true" className="size-3.5" /> Refresh
            </ActionButton>
            <ActionButton tone="danger" onClick={() => onArchiveOpenChange(true)}>
              <Archive aria-hidden="true" className="size-3.5" /> Archive
            </ActionButton>
          </div>
        </div>
        <PageTabs
          aria-label="Company hub sections"
          variant="segmented"
          value={panel}
          onChange={(id) => {
            const next = PANELS.find((entry) => entry.id === id);
            if (next) onPanelChange(next.id);
          }}
          items={PANELS.map((entry) => ({
            id: entry.id,
            label: entry.label,
            count:
              entry.id === "board" && data
                ? data.approvals.filter((approval) => approval.status === "pending").length
                : entry.id === "messages" && data
                  ? data.company.groups.length
                  : entry.id === "workforce" && data
                    ? data.company.employments.length
                    : null,
          }))}
        />
      </section>

      <div role="tabpanel" aria-label={tabLabel} className="min-w-0">
        <CompanyReadState
          what="this company"
          loading={loading}
          error={error}
          onRetry={() => void onReload()}
          empty={
            data ? null : (
              <p className="text-xs text-agent-ink-tertiary">
                Select a company from the portfolio to read its hub.
              </p>
            )
          }
        >
          {data ? (
            <>
              {panel === "overview" && <CompanyOverviewPanel data={data} />}
              {panel === "workforce" && (
                <WorkforcePanel
                  data={data}
                  onReload={onReload}
                  {...(onOpenEmployeeBot ? { onOpenEmployeeBot } : {})}
                  bots={bots}
                  botsLoading={botsLoading}
                  botsError={botsError}
                  onOpenBots={onOpenBots}
                />
              )}
              {panel === "projects" && (
                <ProjectsPanel
                  data={data}
                  onOpenProjectDetails={onOpenProjectDetails}
                  onOpenProjectBoard={onOpenProjectBoard}
                />
              )}
              {panel === "board" && (
                <CompanyBoardPanel
                  data={data}
                  onReload={onReload}
                  onOpenBoard={() => onOpenWorkspace("kanban", "board")}
                />
              )}
              {panel === "messages" && (
                <CompanyMessagesPanel
                  data={data}
                  onReload={onReload}
                  {...(onOpenRoom ? { onOpenRoom } : {})}
                  {...(onOpenEmployeeBot ? { onOpenEmployeeBot } : {})}
                  onOpenMessages={() => onOpenWorkspace("messages", "rooms")}
                />
              )}
              {panel === "settings" && (
                <CompanySettingsPanel
                  data={data}
                  onReload={onReload}
                  onDeleted={onDeleted}
                  onArchiveRequest={() => onArchiveOpenChange(true)}
                />
              )}
            </>
          ) : null}
        </CompanyReadState>
      </div>

      <ConfirmDialog
        open={archiveOpen}
        onCancel={() => onArchiveOpenChange(false)}
        onConfirm={archiveCompany}
        title="Archive this company?"
        description="Archiving marks the company archived and keeps its history. Its projects, rooms and boards stay; the company stops being scheduled."
        confirmLabel="Archive company"
      />
    </div>
  );
}

// --------------------------------------------------------------------------- //
// Workforce
// --------------------------------------------------------------------------- //

function WorkforcePanel({
  data,
  onReload,
  onOpenEmployeeBot,
  bots = [],
  botsLoading = false,
  botsError = null,
  onOpenBots,
}: {
  data: Overview;
  onReload: () => Promise<void>;
  onOpenEmployeeBot?: (handle: string) => void;
  bots?: BotProfile[] | undefined;
  botsLoading?: boolean | undefined;
  botsError?: string | null | undefined;
  onOpenBots?: (() => void) | undefined;
}) {
  const [handle, setHandle] = useState("");
  const [role, setRole] = useState("");
  const [unit, setUnit] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // The workforce action awaiting confirmation, and whether it is in flight.
  // One at a time: two mutations on the same org chart would race the reload.
  const [pendingAction, setPendingAction] = useState<{
    kind: "promote" | "terminate";
    handle: string;
  } | null>(null);
  const [actionBusy, setActionBusy] = useState(false);
  const roster = data.workforce;
  const [view, setView] = useState<"roster" | "assign">("roster");
  const availableBots = bots.filter(
    (bot) =>
      !data.company.employments.some(
        (employment) =>
          employment.status === "active" &&
          employment.agent_handle.toLowerCase() === bot.name.toLowerCase(),
      ),
  );

  const unitName = useCallback(
    (unitId: string | null): string => {
      if (!unitId) return "No unit";
      return data.company.units.find((entry) => entry.unit_id === unitId)?.name ?? "Unknown unit";
    },
    [data.company.units],
  );

  const groups = useMemo(() => {
    const grouped = new Map<string, Employment[]>();
    for (const employment of data.company.employments) {
      const key = unitName(employment.unit_id);
      const rows = grouped.get(key) ?? [];
      rows.push(employment);
      grouped.set(key, rows);
    }
    return [...grouped.entries()].sort(([left], [right]) => left.localeCompare(right));
  }, [data.company.employments, unitName]);

  const hire = async () => {
    setBusy(true);
    setErr(null);
    try {
      await api.hireEmployee(data.company.company_id, {
        handle,
        role_title: role,
        unit_name: unit,
      });
      setHandle("");
      setRole("");
      setUnit("");
      await onReload();
    } catch (e) {
      setErr(reasonOf(e));
    } finally {
      setBusy(false);
    }
  };

  /**
   * Run the confirmed workforce action.
   *
   * A refusal is re-thrown with the Gateway's own reason so ConfirmDialog can
   * render it inline and keep the dialog open for a retry. The old one-click
   * buttons let that rejection escape unhandled: the operator was told nothing.
   */
  const runAction = async () => {
    if (!pendingAction) return;
    setActionBusy(true);
    try {
      if (pendingAction.kind === "promote") {
        await api.promoteEmployee(data.company.company_id, pendingAction.handle);
      } else {
        await api.terminateEmployee(data.company.company_id, pendingAction.handle);
      }
    } catch (cause) {
      throw new Error(reasonOf(cause));
    } finally {
      setActionBusy(false);
    }
    setPendingAction(null);
    try {
      await onReload();
    } catch (cause) {
      setErr(reasonOf(cause));
    }
  };

  return (
    <div className="space-y-3">
      <CompanyTabs
        label="Workforce views"
        tabs={[
          { id: "roster", label: "Roster", count: roster.employment_count ?? null },
          { id: "assign", label: "Assign a bot" },
        ]}
        value={view}
        onChange={(id) => setView(id === "assign" ? "assign" : "roster")}
      />
      <CompanyTabPanel label="Roster" active={view === "roster"}>
        <CompanyCard
          title="Workforce"
          hint="Employees grouped by unit, with their status, reporting line and bot profile."
        >
          {roster.missing_profile_count > 0 ? (
            <Notice
              message={`${roster.missing_profile_count} employee record(s) have no bot profile in the roster: ${roster.missing_profiles.join(", ")}. They exist on the org chart but cannot be dispatched.`}
              tone="warn"
            />
          ) : null}
          {err ? (
            <CompanyReadState
              what="the workforce change"
              errorTitle="The workforce change was refused."
              error={err}
            />
          ) : null}

          <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
            <Tile
              label="Employees"
              value={<MeasuredCount value={roster.employment_count ?? null} />}
              sub={
                typeof roster.active_employment_count === "number"
                  ? `${roster.active_employment_count} active`
                  : "active count not reported"
              }
            />
            <Tile
              label="Missing profiles"
              value={<MeasuredCount value={roster.missing_profile_count ?? null} />}
            />
            <Tile
              label="Unassigned bots"
              value={<MeasuredCount value={roster.unassigned_bot_count ?? null} />}
              sub="in the roster, not in this company"
            />
            <Tile label="Units" value={<MeasuredCount value={data.company.units.length} />} />
          </div>

          {data.company.employments.length === 0 ? (
            <EmptyState
              title="No employees yet"
              hint="Create a bot profile through Bots, then assign it below."
            />
          ) : (
            <div className="space-y-3">
              {groups.map(([groupName, employments]) => (
                <section key={groupName} className="space-y-1.5">
                  <h3 className="flex items-center gap-2 text-xs font-semibold text-agent-ink-secondary">
                    {groupName}
                    <span className="text-agent-ink-tertiary">{employments.length}</span>
                  </h3>
                  <ul className="space-y-1.5">
                    {employments.map((e) => {
                      const missing = roster.missing_profiles.some(
                        (missingHandle) =>
                          missingHandle.toLowerCase() === e.agent_handle.toLowerCase(),
                      );
                      return (
                        <li
                          key={e.employment_id || e.agent_handle}
                          className="flex flex-wrap items-center gap-3 rounded-xl border border-agent-line-subtle p-3"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="flex flex-wrap items-center gap-1.5 text-xs font-semibold">
                              <StateDot state={e.status} />
                              {missing ? (
                                <span title="This employee has no bot profile in the registry yet.">
                                  {e.agent_handle}
                                </span>
                              ) : (
                                <Link
                                  href={botDetailUrl(e.agent_handle)}
                                  className="text-agent-accent-1 hover:underline"
                                  title={`Open ${e.agent_handle}'s full bot profile`}
                                >
                                  {e.agent_handle}
                                </Link>
                              )}
                              <Chip
                                tone={
                                  e.status === "active"
                                    ? "online"
                                    : e.status === "terminated"
                                      ? "neutral"
                                      : "attention"
                                }
                              >
                                {e.employment_type}
                              </Chip>
                            </div>
                            <p className="text-xs text-agent-ink-tertiary">
                              reports to {e.reports_to_handle ?? "nobody"} · backup{" "}
                              {e.backup_agent_handle ?? "none"}
                            </p>
                          </div>
                          <div className="text-xs text-agent-ink-tertiary">
                            score{" "}
                            {e.performance_score === null ? (
                              <Chip title="No performance measurement has been recorded.">
                                not measured
                              </Chip>
                            ) : (
                              String(e.performance_score)
                            )}
                          </div>
                          <div className="flex flex-wrap gap-1.5">
                            <ActionButton
                              onClick={() =>
                                setPendingAction({ kind: "promote", handle: e.agent_handle })
                              }
                              disabled={actionBusy}
                              title={`Confirm before promoting ${e.agent_handle}`}
                            >
                              Promote
                            </ActionButton>
                            <ActionButton
                              tone="danger"
                              onClick={() =>
                                setPendingAction({ kind: "terminate", handle: e.agent_handle })
                              }
                              disabled={actionBusy}
                              title={`Confirm before terminating ${e.agent_handle}`}
                            >
                              Terminate
                            </ActionButton>
                          </div>
                          {onOpenEmployeeBot ? (
                            <ActionButton
                              onClick={() => onOpenEmployeeBot(e.agent_handle)}
                              disabled={missing}
                              title={
                                missing
                                  ? "This employee has no bot profile in the registry yet."
                                  : `Open ${e.agent_handle} in Bots`
                              }
                            >
                              <Bot aria-hidden="true" className="size-3.5" /> Bot profile
                            </ActionButton>
                          ) : null}
                        </li>
                      );
                    })}
                  </ul>
                </section>
              ))}
            </div>
          )}
        </CompanyCard>
      </CompanyTabPanel>

      <CompanyTabPanel label="Assign a bot" active={view === "assign"}>
        <CompanyCard
          title="Assign an existing bot"
          hint="The org chart proposes roles; a bot profile is created in Bots and assigned here."
        >
          <div className="grid gap-2 sm:grid-cols-3">
            <Field label="Bot profile">
              <select
                value={handle}
                onChange={(event) => setHandle(event.target.value)}
                className={inputCls}
                disabled={botsLoading || Boolean(botsError) || availableBots.length === 0}
              >
                <option value="">
                  {botsLoading
                    ? "Loading bot profiles…"
                    : botsError
                      ? "Bot profiles unavailable"
                      : "Select a bot"}
                </option>
                {availableBots.map((bot) => (
                  <option key={bot.name} value={bot.name}>
                    {bot.display_name || bot.name} (@{bot.name})
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Role">
              <input
                value={role}
                onChange={(event) => setRole(event.target.value)}
                placeholder="Senior Data Engineer"
                className={inputCls}
              />
            </Field>
            <Field label="Unit">
              <input
                value={unit}
                onChange={(event) => setUnit(event.target.value)}
                placeholder="Engineering"
                className={inputCls}
              />
            </Field>
          </div>
          <ActionButton
            tone="primary"
            onClick={() => void hire()}
            disabled={busy || !handle || !role || !unit || Boolean(botsError)}
          >
            {busy ? (
              <Loader2 aria-hidden="true" className="size-3.5 motion-safe:animate-spin" />
            ) : (
              <Plus aria-hidden="true" className="size-3.5" />
            )}{" "}
            Assign bot
          </ActionButton>
          {botsError ? (
            <Notice message={`Bot profiles could not be loaded: ${botsError}`} tone="warn" />
          ) : null}
          {!botsLoading && !botsError && availableBots.length === 0 ? (
            <p className="text-xs text-agent-ink-tertiary">
              No unassigned bot profiles are available. Create one in Bots first.
              {onOpenBots ? (
                <button
                  type="button"
                  onClick={onOpenBots}
                  className={`ml-1 text-agent-accent-1 hover:underline ${focusRing}`}
                >
                  Open Bots
                </button>
              ) : null}
            </p>
          ) : null}
        </CompanyCard>
      </CompanyTabPanel>

      <ConfirmDialog
        open={pendingAction !== null}
        onCancel={() => setPendingAction(null)}
        onConfirm={runAction}
        title={
          pendingAction?.kind === "terminate"
            ? `Terminate ${pendingAction.handle}?`
            : `Promote ${pendingAction?.handle ?? "this employee"}?`
        }
        description={
          pendingAction?.kind === "terminate"
            ? "Termination marks the employment terminated, re-points its reporting lines and fails over its duties. It cannot be undone from here."
            : "Promotion raises this employee's rank in the org chart. It does not widen their authority grant."
        }
        confirmLabel={
          pendingAction?.kind === "terminate" ? "Terminate employee" : "Promote employee"
        }
        destructive={pendingAction?.kind === "terminate"}
      />
    </div>
  );
}

// --------------------------------------------------------------------------- //
// Projects
// --------------------------------------------------------------------------- //

function ProjectsPanel({
  data,
  onOpenProjectDetails,
  onOpenProjectBoard,
}: {
  data: Overview;
  /** Open a linked project's full read. Optional: the panel works without it. */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
  /** Open a linked project's board. Optional: the panel works without it. */
  onOpenProjectBoard?: ((projectId: string) => void) | undefined;
}) {
  const [pid, setPid] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [ok, setOk] = useState<string | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectsNote, setProjectsNote] = useState<string | null>(null);
  const [loadingProjects, setLoadingProjects] = useState(true);

  const loadProjects = useCallback(async () => {
    setLoadingProjects(true);
    setProjectsNote(null);
    try {
      setProjects(await listProjects());
    } catch (error) {
      setProjectsNote(reasonOf(error));
    } finally {
      setLoadingProjects(false);
    }
  }, []);

  useInitialLoad(loadProjects);

  const linked = new Set(data.company.projects.map((project) => project.project_id));
  const available = projects.filter((project) => !linked.has(project.id));

  return (
    <div className="space-y-3">
      <CompanyCard
        title="Linked projects"
        hint="A company links to projects you already own. It never creates a second copy of one."
      >
        <CompanyReadState
          what="the project catalogue"
          loading={loadingProjects}
          error={projectsNote}
          onRetry={() => void loadProjects()}
          empty={
            projects.length === 0 ? (
              <p className="text-xs text-agent-ink-tertiary">
                There are no projects to link yet. Create one in Projects first.
              </p>
            ) : null
          }
        >
          <div className="grid gap-2 sm:grid-cols-[1fr_auto] sm:items-end">
            <Field
              label="Existing project"
              hint={
                available.length === 0
                  ? "All projects are already linked, or there are none to link."
                  : "Pick a project you already own; the company never creates a copy."
              }
            >
              <select
                value={pid}
                onChange={(event) => setPid(event.target.value)}
                className={inputCls}
                aria-label="Project to link to company"
              >
                <option value="">Choose a project…</option>
                <ProjectOptionItems projects={available} />
              </select>
            </Field>
            <ActionButton
              tone="primary"
              onClick={() => {
                setErr(null);
                setOk(null);
                void api
                  .attachProject(data.company.company_id, { project_id: pid })
                  .then(() => {
                    setOk(`Linked ${pid}.`);
                    setPid("");
                  })
                  .catch((failure: unknown) => setErr(reasonOf(failure)));
              }}
              disabled={!pid}
            >
              <GitBranch aria-hidden="true" className="size-3.5" /> Link
            </ActionButton>
          </div>
        </CompanyReadState>

        {err ? (
          <CompanyReadState
            what="the project link"
            errorTitle="The project link was refused."
            error={err}
          />
        ) : null}
        {ok ? <Notice message={ok} /> : null}

        {data.company.projects.length === 0 ? (
          <EmptyState
            title="No projects linked"
            hint="Link an existing project above to see it on the company portfolio."
          />
        ) : (
          <ul className="space-y-1.5">
            {data.company.projects.map((p) => (
              <li
                key={p.project_id}
                className="flex flex-wrap items-center gap-2 rounded-xl border border-agent-line-subtle p-3"
              >
                <span className="text-xs font-semibold text-agent-ink-primary">
                  {p.title || p.project_id}
                </span>
                <Chip>{p.project_id}</Chip>
                <Chip tone={p.status === "active" ? "online" : "neutral"}>{p.status}</Chip>
                {p.status_basis === "unmeasured" ? (
                  <Chip title="The project store has not reported this project's status yet.">
                    not measured
                  </Chip>
                ) : null}
                <div className="ml-auto inline-flex flex-wrap items-center gap-1">
                  {onOpenProjectBoard ? (
                    <ActionButton
                      onClick={() => onOpenProjectBoard(p.project_id)}
                      title={`Open ${p.title || p.project_id}'s board in the Kanban view, filtered to this project`}
                    >
                      <LayoutGrid aria-hidden="true" className="size-3.5" /> Board
                    </ActionButton>
                  ) : null}
                  {onOpenProjectDetails ? (
                    <ActionButton
                      onClick={() => onOpenProjectDetails(p.project_id)}
                      title={`Open the full read of ${p.title || p.project_id}`}
                    >
                      <ExternalLink aria-hidden="true" className="size-3.5" /> Full details
                    </ActionButton>
                  ) : null}
                </div>
              </li>
            ))}
          </ul>
        )}
      </CompanyCard>
    </div>
  );
}

// --------------------------------------------------------------------------- //
// New company
// --------------------------------------------------------------------------- //

function NewCompanyForm({ onCreated }: { onCreated: () => Promise<void> }) {
  const [prompt, setPrompt] = useState("");
  const [name, setName] = useState("");
  const [archetypes, setArchetypes] = useState<api.CompanyArchetype[]>([]);
  const [archetype, setArchetype] = useState<string | null>(null);
  const [budget, setBudget] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [preview, setPreview] = useState<Record<string, unknown> | null>(null);

  useEffect(() => {
    api
      .listArchetypes()
      .then(setArchetypes)
      .catch((e) => setErr(reasonOf(e)));
  }, []);

  const doPreview = useCallback(async () => {
    setErr(null);
    try {
      setPreview(
        await api.previewBlueprint({
          prompt,
          ...(name ? { name } : {}),
          archetype,
          budget_daily_usd: budget.trim() === "" ? null : Number(budget),
        }),
      );
    } catch (e) {
      setErr(reasonOf(e));
    }
  }, [prompt, name, archetype, budget]);

  const create = async () => {
    setBusy(true);
    setErr(null);
    try {
      await api.createCompany({
        prompt,
        name: name || "Autonomous Company",
        archetype,
        budget_daily_usd: budget.trim() === "" ? null : Number(budget),
        hire: false,
      });
      await onCreated();
    } catch (e) {
      setErr(reasonOf(e));
    } finally {
      setBusy(false);
    }
  };

  const headcount = useMemo(() => {
    const blueprint = (preview?.["blueprint"] ?? null) as { headcount?: number } | null;
    return blueprint?.headcount ?? null;
  }, [preview]);

  return (
    <section className="space-y-3 rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4">
      <h2 className="flex items-center gap-1.5 text-sm font-semibold text-agent-ink-primary">
        <Building2 aria-hidden="true" className="size-3.5" /> New company
      </h2>
      {err ? <ErrorBox message={err} /> : null}
      <Field
        label="Mission"
        hint="One plain sentence. Everything else - objectives, departments, duties - is proposed from this."
      >
        <textarea
          value={prompt}
          onChange={(event) => setPrompt(event.target.value)}
          rows={3}
          className={inputCls}
        />
      </Field>
      <div className="grid gap-2 sm:grid-cols-3">
        <Field label="Name">
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="Optional"
            className={inputCls}
          />
        </Field>
        <Field label="Archetype" hint="Leave on auto to detect it from the mission.">
          <select
            value={archetype ?? "auto"}
            onChange={(event) =>
              setArchetype(event.target.value === "auto" ? null : event.target.value)
            }
            className={inputCls}
          >
            <option value="auto">Detect automatically</option>
            {archetypes.map((entry) => (
              <option key={entry.archetype} value={entry.archetype}>
                {entry.display_name}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Daily ceiling (USD)" hint="Required before the loop will spend anything.">
          <input
            value={budget}
            onChange={(event) => setBudget(event.target.value)}
            inputMode="decimal"
            placeholder="5.00"
            className={inputCls}
          />
        </Field>
      </div>
      <p className="text-xs text-agent-ink-tertiary">
        The org chart proposes roles only. Create and configure bots through Bots, then assign them
        from the company Workforce panel.
      </p>
      <div className="flex flex-wrap gap-2">
        <Btn variant="ghost" onClick={() => void doPreview()} disabled={prompt.length < 5}>
          Preview org chart
        </Btn>
        <Btn onClick={() => void create()} disabled={busy || prompt.length < 5}>
          {busy ? (
            <Loader2 aria-hidden="true" className="size-3.5 motion-safe:animate-spin" />
          ) : (
            <Plus aria-hidden="true" className="size-3.5" />
          )}{" "}
          Create company
        </Btn>
      </div>
      {preview ? (
        <div className="space-y-1 rounded-xl border border-agent-line-subtle p-3 text-xs">
          <p className="text-xs font-semibold text-agent-ink-primary">Proposed org chart</p>
          <p className="text-agent-ink-secondary">
            Headcount: <MeasuredCount value={headcount} />
          </p>
          {Array.isArray(preview["employees"]) ? (
            <ul className="space-y-0.5 text-agent-ink-secondary">
              {(preview["employees"] as Array<Record<string, unknown>>).map((employee) => (
                <li
                  key={
                    optStr(employee["handle"]) ??
                    optStr(employee["id"]) ??
                    optStr(employee["role"]) ??
                    JSON.stringify(employee)
                  }
                >
                  • {String(employee["handle"])} - {String(employee["role"])} (
                  {String(employee["unit"])})
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}

export default CompanySection;
