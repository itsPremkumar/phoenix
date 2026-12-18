"use client";

import { useId, useMemo, useState, type ReactNode } from "react";
import { Compass, RefreshCw, Search } from "lucide-react";

import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
  pageTabIds,
} from "@/components/patterns";
import { Badge, Btn, ErrorBox, SkeletonList, StatCard } from "@/components/ui";
import {
  fetchOverview,
  type OverviewDomain,
  type OverviewDomainId,
  type OverviewSnapshot,
} from "@/lib/overview";
import { useAsyncRead } from "@/lib/use-async-read";
import {
  railGroups,
  VIEW_REGISTRY,
  workspaceViewUrl,
  type RailGroup,
  type WorkspaceView,
} from "@/lib/workspace-view";

/**
 * The Overview is a map of the workspace, not a second catalogue of it.
 *
 * Every card below is derived from the one rail registry
 * (`lib/workspace-view.ts`): the id, label, blurb, icon and group all come from
 * `VIEW_REGISTRY`, and the live count comes from the Overview domain the view
 * measures. Before this file followed the registry it hand-maintained its own
 * CARDS list, so a view added to the rail silently never appeared here and a
 * renamed one showed two different names on two screens.
 */
export interface OverviewCard {
  view: WorkspaceView;
  label: string;
  blurb: string;
  icon: (typeof VIEW_REGISTRY)[number]["icon"];
  group: RailGroup;
  groupLabel: string;
  /** The live Overview domain this view's count comes from, or null. */
  domain: OverviewDomainId | null;
}

/** A rail group with its cards, in rail order. */
export interface OverviewGroup {
  id: RailGroup;
  label: string;
  cards: OverviewCard[];
}

/**
 * Which live domain each view's count comes from.
 *
 * A view with no entry renders no count at all. That absence is deliberate:
 * a fabricated zero would say "there are none" about something the snapshot
 * never measured.
 */
const OVERVIEW_DOMAIN_BY_VIEW: Partial<Record<WorkspaceView, OverviewDomainId>> = {
  bots: "bots",
  projects: "projects",
  workflows: "workflows",
  skills: "skills",
  memory: "memory",
  scheduled: "scheduled",
  channels: "channels",
  agents: "agents",
  runs: "runs",
};

/**
 * Every view as a card, grouped in rail order.
 *
 * Exported for the unit test: the registry is the only catalogue, so the test
 * asserts this derivation covers each view id exactly once instead of trusting
 * a second hand-maintained list.
 */
export function overviewGroups(): OverviewGroup[] {
  return railGroups().map((group) => ({
    id: group.id,
    label: group.label,
    cards: group.views.flatMap((view) => {
      const entry = VIEW_REGISTRY.find((candidate) => candidate.id === view);
      if (!entry) return [];
      return [
        {
          view: entry.id,
          label: entry.label,
          blurb: entry.blurb,
          icon: entry.icon,
          group: group.id,
          groupLabel: group.label,
          domain: OVERVIEW_DOMAIN_BY_VIEW[entry.id] ?? null,
        },
      ];
    }),
  }));
}

/**
 * Filter the cards by label, blurb or group name.
 *
 * Groups left with no cards are dropped, so a search never renders an empty
 * heading. Exported for the unit test, which drives it directly.
 */
export function filterOverviewGroups(groups: OverviewGroup[], query: string): OverviewGroup[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return groups;
  const matches = (card: OverviewCard): boolean =>
    card.label.toLowerCase().includes(needle) ||
    card.blurb.toLowerCase().includes(needle) ||
    card.groupLabel.toLowerCase().includes(needle);
  return groups
    .map((group) => ({ ...group, cards: group.cards.filter(matches) }))
    .filter((group) => group.cards.length > 0);
}

export interface OverviewCountBadge {
  text: string;
  tone: "green" | "amber" | "gray" | "blue";
}

/**
 * The one count badge for a card.
 *
 * `null` is "not reported" and never `0`: zero is a count the server measured,
 * while null means it did not answer. A subsystem switched off in configuration
 * is not a failed read either, so it says so instead of "did not answer".
 */
export function overviewCountBadge(
  count: number | null,
  error: string | null,
  configuredOff: boolean,
): OverviewCountBadge {
  const tone = error ? (configuredOff ? "gray" : "amber") : count === null ? "gray" : "blue";
  const text = configuredOff ? "off by config" : count === null ? "— not reported" : `${count} live`;
  return { text, tone };
}

/** One view card: a real link that also switches the in-app section. */
function ViewCard(props: {
  card: OverviewCard;
  live: OverviewDomain | undefined;
  onOpen: (view: WorkspaceView) => void;
}) {
  const { card, live } = props;
  const count = live?.count ?? null;
  const error = live?.error ?? null;
  const configuredOff = live?.configuredOff ?? false;
  const detail = live?.detail ?? null;
  const preview = live?.preview ?? [];
  const badge = overviewCountBadge(count, error, configuredOff);
  const Icon = card.icon;
  const open = () => props.onOpen(card.view);

  return (
    <a
      href={workspaceViewUrl(card.view)}
      aria-label={`Open ${card.label} (${card.groupLabel})`}
      data-overview-view={card.view}
      onClick={(event) => {
        // Keep the href real: a modified click (new tab, download) must reach
        // the browser untouched; only a plain left click is handled in-app.
        if (
          event.defaultPrevented ||
          event.button !== 0 ||
          event.metaKey ||
          event.ctrlKey ||
          event.shiftKey ||
          event.altKey
        ) {
          return;
        }
        event.preventDefault();
        open();
      }}
      onKeyDown={(event) => {
        // Enter activates a link natively; Space does not.
        if (event.key === " ") {
          event.preventDefault();
          open();
        }
      }}
      className={`group flex h-full flex-col gap-2 rounded-2xl border bg-agent-surface-card p-3.5 text-left transition-colors dur-fast hover:border-agent-line-strong hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas ${
        error ? "border-agent-status-attention" : "border-agent-line-subtle"
      }`}
    >
      <span className="flex items-start gap-2">
        <span
          aria-hidden="true"
          className="flex size-8 shrink-0 items-center justify-center rounded-xl bg-agent-surface-raised text-agent-ink-primary"
        >
          <Icon className="size-4" />
        </span>
        <span className="min-w-0 flex-1">
          <span className="flex flex-wrap items-center gap-2">
            <h3 className="text-sm font-semibold leading-tight text-agent-ink-primary">{card.label}</h3>
            {card.domain ? (
              <Badge tone={badge.tone} title={error ?? detail ?? "Live count"}>
                {badge.text}
              </Badge>
            ) : null}
          </span>
          <span className="mt-0.5 block text-xs text-agent-ink-secondary">{card.blurb}</span>
        </span>
      </span>
      {error ? (
        configuredOff ? (
          <span className="rounded-lg bg-agent-surface-raised px-2.5 py-1.5 text-[11px] text-agent-ink-secondary">
            Off by configuration — {error}
          </span>
        ) : (
          <span className="rounded-lg bg-agent-surface-raised px-2.5 py-1.5 text-[11px] text-agent-status-attention">
            Did not answer — {error}
          </span>
        )
      ) : (
        <>
          {detail ? <span className="font-mono text-[11px] text-agent-ink-tertiary">{detail}</span> : null}
          {preview.length > 0 ? (
            <span className="block space-y-0.5 text-[11px] text-agent-ink-tertiary">
              {preview.map((item, index) => (
                <span key={index} className="block truncate">
                  · {item}
                </span>
              ))}
            </span>
          ) : null}
        </>
      )}
      <span
        aria-hidden="true"
        className="mt-auto text-[11px] font-medium text-agent-ink-tertiary transition-colors group-hover:text-agent-ink-primary"
      >
        Open →
      </span>
    </a>
  );
}

/** The page's real domains: the view map, the live snapshot, the unanswered reads. */
type OverviewTab = "atlas" | "snapshot" | "attention";

const OVERVIEW_TABS: ReadonlyArray<{ id: OverviewTab; label: string }> = [
  { id: "atlas", label: "Atlas" },
  { id: "snapshot", label: "Snapshot" },
  { id: "attention", label: "Attention" },
];

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * The strip and its panels share one id base through `pageTabIds`, so each tab
 * controls a panel that actually exists and each panel is named by its tab.
 * Inactive panels are hidden, not unmounted: the filter text and the retained
 * snapshot survive a look at another tab.
 */
function OverviewTabPanel(props: {
  id: OverviewTab;
  active: boolean;
  baseId: string;
  children: ReactNode;
}) {
  const ids = pageTabIds(props.baseId, props.id);
  return (
    <div role="tabpanel" id={ids.panel} aria-labelledby={ids.tab} hidden={!props.active} className="space-y-4">
      {props.children}
    </div>
  );
}

/** The domains a snapshot measures, in the order the loading sentence names them. */
const OVERVIEW_DOMAINS: readonly OverviewDomainId[] = [
  "bots",
  "projects",
  "workflows",
  "skills",
  "memory",
  "scheduled",
  "channels",
  "agents",
  "runs",
];

export function OverviewSection(props: { onOpenView: (v: WorkspaceView) => void }) {
  // The snapshot is retained through a reload and through a failed reload
  // (the card badges keep showing the last measured counts under the
  // error banner), while `loading` still drives the "reading live state…"
  // text and grid placeholder.
  const { read: snapshotRead, reload } = useAsyncRead<OverviewSnapshot>({
    load: fetchOverview,
    keepPrevious: true,
  });
  const snapshot =
    snapshotRead.state === "ok"
      ? snapshotRead.value
      : snapshotRead.state === "error"
        ? snapshotRead.previous ?? null
        : null;
  const loading =
    snapshotRead.state === "loading" ||
    (snapshotRead.state === "ok" && snapshotRead.stale === true);
  const loadError = snapshotRead.state === "error" ? snapshotRead.reason : null;
  const [query, setQuery] = useState("");
  // The page's domains, navigated by PageTabs. The atlas opens first because
  // it is the map this page exists to be.
  const [tab, setTab] = useState<OverviewTab>("atlas");
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();

  const byDomain = useMemo(() => {
    const map = new Map<OverviewDomainId, OverviewDomain>();
    for (const domain of snapshot?.domains ?? []) map.set(domain.id, domain);
    return map;
  }, [snapshot]);

  const groups = overviewGroups();
  const filtered = filterOverviewGroups(groups, query);
  const totalCards = groups.reduce((sum, group) => sum + group.cards.length, 0);
  const shownCards = filtered.reduce((sum, group) => sum + group.cards.length, 0);

  const measured = OVERVIEW_DOMAINS
    .map((id) => byDomain.get(id)?.count ?? null)
    .filter((count): count is number => count !== null);
  const failedNames = snapshot?.failed ?? [];
  const hasSnapshot = snapshot !== null;

  /*
   * One read feeds three domains, so each domain gets the same four honest
   * states rather than one page-wide early return. A panel whose data already
   * arrived keeps showing it when a later refresh fails; the page-level error
   * box carries that failure, and the boundary shows it in place of an empty
   * state only when this domain has nothing to show.
   */
  const readBoundary = (opts: {
    empty?: boolean;
    emptyState?: ReactNode;
    skeleton?: ReactNode;
    children: ReactNode;
  }) => (
    <StateBoundary
      loading={loading && !hasSnapshot}
      error={!hasSnapshot ? loadError : null}
      empty={opts.empty ?? false}
      emptyState={opts.emptyState}
      onRetry={reload}
      skeleton={opts.skeleton}
    >
      {opts.children}
    </StateBoundary>
  );

  /* A count appears only when its read actually answered: an absent snapshot is
     not a count of zero, and a stale count beside a failed read is not one either. */
  const tabCounts: Record<OverviewTab, number | null> = {
    atlas: totalCards,
    snapshot: hasSnapshot ? measured.length : null,
    attention: hasSnapshot ? failedNames.length : null,
  };
  const tabItems = OVERVIEW_TABS.map((item) => ({ id: item.id, label: item.label, count: tabCounts[item.id] }));

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = OVERVIEW_TABS.find((item) => item.id === id);
    if (next) setTab(next.id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Overview"
          description="Every agent, project, run, memory, skill and system surface in one map. Counts are read live; a dash means the server did not answer, never zero."
          badge={
            snapshot ? (
              <Badge tone={failedNames.length === 0 ? "green" : "amber"}>
                {failedNames.length === 0 ? "all live" : `${failedNames.length} unanswered`}
              </Badge>
            ) : undefined
          }
          actions={
            <Btn variant="ghost" onClick={reload} title="Re-read every subsystem">
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              id={tabsBaseId}
              aria-label="Overview domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              variant="underline"
              getPanelId={(tabId) => pageTabIds(tabsBaseId, tabId).panel}
            />
          }
        />

        {loadError && <ErrorBox message={loadError} onRetry={reload} />}

        {/* ── Atlas: the map of every workspace view ───────────────────── */}
        <OverviewTabPanel id="atlas" active={tab === "atlas"} baseId={tabsBaseId}>
          <SettingsCard title="Find a view" description="Filter by a view's name, its blurb or its group.">
            <div className="flex flex-wrap items-center gap-2 py-3">
              <Search className="size-3.5 shrink-0 text-agent-ink-tertiary" aria-hidden="true" />
              <input
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder="Filter everything — try 'memory', 'run', 'channel'…"
                aria-label="Filter overview cards"
                className="min-w-40 flex-1 rounded-xl border border-agent-line-subtle bg-agent-surface-card px-3 py-2 text-xs text-agent-ink-primary placeholder:text-agent-ink-tertiary focus:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
              />
              {query ? (
                <span className="text-xs text-agent-ink-tertiary">
                  {shownCards}/{totalCards} shown
                </span>
              ) : null}
            </div>
          </SettingsCard>

          {filtered.length === 0 ? (
            <div className="rounded-2xl border border-dashed border-agent-line-subtle bg-agent-surface-card px-6 py-10 text-center">
              <p className="text-sm font-medium text-agent-ink-primary">No view matches “{query}”</p>
              <p className="mt-1 text-xs text-agent-ink-secondary">
                Try “bot”, “project”, “memory”, “run” or clear the filter.
              </p>
              <div className="mt-3 flex justify-center">
                <Btn variant="ghost" onClick={() => setQuery("")}>
                  Clear filter
                </Btn>
              </div>
            </div>
          ) : (
            filtered.map((group) => {
              if (group.cards.length === 0) return null;
              return (
                <section key={group.id} aria-label={group.label} className="space-y-2">
                  <div className="flex items-center gap-2 pt-1">
                    <h2 className="text-xs font-bold uppercase tracking-wider text-agent-ink-tertiary">
                      {group.label}
                    </h2>
                    <span className="text-xs text-agent-ink-tertiary">· {group.cards.length}</span>
                    <div className="h-px flex-1 bg-agent-line-subtle" />
                  </div>
                  <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
                    {group.cards.map((card) => (
                      <ViewCard
                        key={card.view}
                        card={card}
                        live={card.domain ? byDomain.get(card.domain) : undefined}
                        onOpen={props.onOpenView}
                      />
                    ))}
                  </div>
                </section>
              );
            })
          )}
        </OverviewTabPanel>

        {/* ── Snapshot: what the live read measured ───────────────────── */}
        <OverviewTabPanel id="snapshot" active={tab === "snapshot"} baseId={tabsBaseId}>
          <section className="space-y-3 rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4">
            <div className="flex flex-wrap items-center gap-2">
              <Compass className="size-4 text-agent-ink-primary" aria-hidden="true" />
              <h2 className="min-w-40 flex-1 text-xs font-semibold text-agent-ink-primary">Workspace at a glance</h2>
              <span className="text-xs text-agent-ink-tertiary">
                {loading ? "reading live state…" : snapshot ? `read ${new Date(snapshot.fetchedAt).toLocaleTimeString()}` : "not read yet"}
              </span>
            </div>
            {readBoundary({
              skeleton: (
                <p className="text-[11px] text-agent-ink-secondary">
                  Reading bots, projects, workflows, skills, memory, schedules, channels, agents and runs — each on its own request…
                </p>
              ),
              children: (
                <div className="grid grid-cols-2 gap-2 sm:grid-cols-5">
                  {[
                    { label: "Bots", value: byDomain.get("bots")?.count ?? null },
                    { label: "Projects", value: byDomain.get("projects")?.count ?? null },
                    { label: "Workflows", value: byDomain.get("workflows")?.count ?? null },
                    { label: "Skills", value: byDomain.get("skills")?.count ?? null },
                    { label: "Agents", value: byDomain.get("agents")?.count ?? null },
                  ].map((stat) => (
                    <StatCard
                      key={stat.label}
                      label={stat.label}
                      value={stat.value === null ? "—" : stat.value.toLocaleString()}
                      sub={stat.value === null ? "not reported" : measured.length > 0 ? "live" : undefined}
                    />
                  ))}
                </div>
              ),
            })}
            <p className="text-xs text-agent-ink-secondary">
              Legend: <strong>—</strong> = server did not report (not zero) · <strong>0</strong> = server measured zero ·{" "}
              <strong>attention border</strong> = that subsystem did not answer, reason shown.
            </p>
          </section>
        </OverviewTabPanel>

        {/* ── Attention: the reads that did not answer ────────────────── */}
        <OverviewTabPanel id="attention" active={tab === "attention"} baseId={tabsBaseId}>
          <SettingsCard
            title="Unanswered subsystems"
            description="Every read that failed is named here with the server's reason; the rest of the snapshot stays live."
          >
            <div className="py-3">
              {readBoundary({
                empty: failedNames.length === 0,
                emptyState: (
                  <p className="text-xs text-agent-ink-secondary">Every subsystem answered on the last read.</p>
                ),
                skeleton: <SkeletonList rows={2} />,
                children:
                  failedNames.length > 0 ? (
                    <>
                      <div className="rounded-xl border border-agent-status-attention bg-agent-surface-raised px-3 py-2.5 text-xs text-agent-ink-secondary">
                        <span className="font-medium text-agent-ink-primary">
                          {failedNames.length} subsystem{failedNames.length === 1 ? "" : "s"} did not answer:
                        </span>{" "}
                        {failedNames.join(", ")}. Those cards show the server&apos;s reason — the rest is live.
                      </div>
                      <div className="mt-3 divide-y divide-agent-line-subtle">
                        {failedNames.map((name) => {
                          const domain = snapshot?.domains.find((candidate) => candidate.id === name);
                          return (
                            <SettingsRow
                              key={name}
                              label={name}
                              description={domain?.error ?? "reason not reported"}
                            >
                              <Badge tone={domain?.configuredOff ? "gray" : "amber"}>
                                {domain?.configuredOff ? "off by config" : "did not answer"}
                              </Badge>
                            </SettingsRow>
                          );
                        })}
                      </div>
                    </>
                  ) : null,
              })}
            </div>
          </SettingsCard>
        </OverviewTabPanel>
      </div>
    </div>
  );
}
