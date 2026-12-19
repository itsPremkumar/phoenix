// The design-system catalog - every primitive, page pattern and shared agent
// primitive in one page, plus the token palette read back from the CSS.
//
// This route is a development surface, not a product screen: it renders no
// backend data, every demo is driven by local state, and the token swatches
// read their values from `globals.css` through `getComputedStyle` so the
// catalog cannot drift from the stylesheet it documents. Keeping it in the app
// (rather than adding Storybook) means the demos are the same components the
// product ships, under the same Tailwind build.
import * as React from "react";
import { Plus } from "lucide-react";

import {
  Badge,
  Button,
  SearchField,
  StatusBadge,
  StatusDot,
  Tabs,
  Toolbar,
} from "@/components/primitives";
import type { TabItem } from "@/components/primitives";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Dialog } from "@/components/primitives/overlays/Dialog";
import { Sheet } from "@/components/primitives/overlays/Sheet";
import {
  AgentAvatar,
  AgentCard,
  AttentionBadge,
  MachineGroup,
  StatusDot as AgentStatusDot,
} from "@/components/agents/shared";
import type { AgentRosterItem, AgentStatus } from "@/types/agents";
import {
  AttentionList,
  DataTablePage,
  MasterDetail,
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import type { AttentionItem, DataColumn, PageTabItem } from "@/components/patterns";

/* ══ Page structure ═══════════════════════════════════════════════════════════ */

const SECTION_INDEX = [
  { id: "tokens", label: "Tokens" },
  { id: "primitives", label: "Primitives" },
  { id: "patterns", label: "Patterns" },
  { id: "agent-primitives", label: "Agent primitives" },
];

interface SectionProps {
  id: string;
  title: string;
  description: string;
  children: React.ReactNode;
}

function Section({ id, title, description, children }: SectionProps): React.ReactElement {
  const headingId = `${id}-heading`;
  return (
    <section id={id} aria-labelledby={headingId} className="flex scroll-mt-6 flex-col gap-4">
      <div className="flex flex-col gap-1 border-b border-agent-line-subtle pb-2">
        <h2 id={headingId} className="text-lg font-semibold text-agent-ink-primary">
          {title}
        </h2>
        <p className="max-w-3xl text-sm text-agent-ink-secondary">{description}</p>
      </div>
      {children}
    </section>
  );
}

interface DemoProps {
  title: string;
  note?: string;
  children: React.ReactNode;
}

/**
 * One captioned demo. The title names the component and the note says what the
 * combination is meant to show, so a screenshot of any box is self-explanatory.
 */
function Demo({ title, note, children }: DemoProps): React.ReactElement {
  return (
    <div
      data-slot="demo"
      className="flex flex-col gap-3 rounded-2xl border border-agent-line-subtle bg-agent-surface-panel p-4"
    >
      <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
        <h3 className="text-sm font-semibold text-agent-ink-primary">{title}</h3>
        {note ? <p className="text-xs text-agent-ink-secondary">{note}</p> : null}
      </div>
      <div className="flex min-w-0 flex-col gap-3">{children}</div>
    </div>
  );
}

/* ══ Tokens ═══════════════════════════════════════════════════════════════════ */

interface TokenEntry {
  name: string;
  role: string;
}

const TOKEN_GROUPS: Array<{ title: string; tokens: TokenEntry[] }> = [
  {
    title: "Surface",
    tokens: [
      { name: "--agent-surface-canvas", role: "Canvas" },
      { name: "--agent-surface-panel", role: "Panel" },
      { name: "--agent-surface-card", role: "Card" },
      { name: "--agent-surface-raised", role: "Raised" },
      { name: "--agent-surface-overlay", role: "Overlay" },
    ],
  },
  {
    title: "Ink",
    tokens: [
      { name: "--agent-ink-primary", role: "Primary" },
      { name: "--agent-ink-secondary", role: "Secondary" },
      { name: "--agent-ink-tertiary", role: "Tertiary" },
      { name: "--agent-ink-disabled", role: "Disabled" },
    ],
  },
  {
    title: "Line",
    tokens: [
      { name: "--agent-line-subtle", role: "Subtle" },
      { name: "--agent-line-default", role: "Default" },
      { name: "--agent-line-strong", role: "Strong" },
      { name: "--agent-line-focus", role: "Focus" },
    ],
  },
  {
    title: "Status",
    tokens: [
      { name: "--agent-status-online", role: "Online" },
      { name: "--agent-status-busy", role: "Busy" },
      { name: "--agent-status-attention", role: "Attention" },
      { name: "--agent-status-error", role: "Error" },
      { name: "--agent-status-offline", role: "Offline" },
      { name: "--agent-status-paused", role: "Paused" },
    ],
  },
  {
    title: "Accent",
    tokens: [
      { name: "--agent-accent-1", role: "Accent 1" },
      { name: "--agent-accent-2", role: "Accent 2" },
      { name: "--agent-accent-3", role: "Accent 3" },
      { name: "--agent-accent-4", role: "Accent 4" },
      { name: "--agent-accent-5", role: "Accent 5" },
      { name: "--agent-accent-6", role: "Accent 6" },
      { name: "--agent-accent-7", role: "Accent 7" },
      { name: "--agent-accent-8", role: "Accent 8" },
    ],
  },
];

const TYPE_SCALE = [
  { className: "text-xs", label: "text-xs" },
  { className: "text-sm", label: "text-sm" },
  { className: "text-base", label: "text-base" },
  { className: "text-lg", label: "text-lg" },
  { className: "text-xl", label: "text-xl" },
  { className: "text-2xl", label: "text-2xl" },
];

const RADII = [
  { className: "rounded-sm", label: "rounded-sm" },
  { className: "rounded-md", label: "rounded-md" },
  { className: "rounded-lg", label: "rounded-lg" },
  { className: "rounded-xl", label: "rounded-xl" },
  { className: "rounded-2xl", label: "rounded-2xl" },
  { className: "rounded-full", label: "rounded-full" },
];

/**
 * Resolve one CSS custom property from the document root.
 *
 * Reading through `getComputedStyle` is what keeps the catalog honest: the
 * swatch shows whatever `globals.css` actually declares, including `var()`
 * indirections, rather than a second copy of the value in TypeScript.
 */
function useCssVariable(name: string): string {
  // The value lives in the document's CSSOM, not in React: read it as an
  // external store so a theme switch re-reads instead of the swatch keeping a
  // stale copy captured on mount.
  const subscribe = React.useCallback((onChange: () => void) => {
    if (typeof document === "undefined") return () => {};
    const observer = new MutationObserver(onChange);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "style", "data-theme"],
    });
    return () => observer.disconnect();
  }, []);
  const getSnapshot = React.useCallback(
    () =>
      typeof document === "undefined"
        ? ""
        : getComputedStyle(document.documentElement).getPropertyValue(name).trim(),
    [name],
  );
  return React.useSyncExternalStore(subscribe, getSnapshot, () => "");
}

function TokenSwatch({ token }: { token: TokenEntry }): React.ReactElement {
  const resolved = useCssVariable(token.name);
  return (
    <div
      data-slot="token-swatch"
      className="flex min-w-0 items-center gap-3 rounded-xl border border-agent-line-subtle bg-agent-surface-panel p-3"
    >
      <span
        aria-hidden="true"
        className="size-10 shrink-0 rounded-lg border border-agent-line-default"
        style={{ background: `hsl(var(${token.name}))` }}
      />
      <span className="min-w-0">
        <span className="block text-sm font-medium text-agent-ink-primary">{token.role}</span>
        <code className="block truncate text-xs text-agent-ink-secondary">{token.name}</code>
        <span className="block truncate text-xs text-agent-ink-tertiary">
          {resolved || "resolving at runtime"}
        </span>
      </span>
    </div>
  );
}

function TokenGroup({ title, tokens }: { title: string; tokens: TokenEntry[] }): React.ReactElement {
  return (
    <div className="flex flex-col gap-2">
      <h3 className="text-sm font-semibold text-agent-ink-primary">{title}</h3>
      <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
        {tokens.map((token) => (
          <TokenSwatch key={token.name} token={token} />
        ))}
      </div>
    </div>
  );
}

function TokensSection(): React.ReactElement {
  const radius = useCssVariable("--radius");
  return (
    <Section
      id="tokens"
      title="Tokens"
      description="The semantic layer declared in globals.css. Every swatch reads its value from the CSS variable at runtime, so this catalog cannot drift from the stylesheet."
    >
      {TOKEN_GROUPS.map((group) => (
        <TokenGroup key={group.title} title={group.title} tokens={group.tokens} />
      ))}

      <Demo title="Type scale" note="The six sizes the interface uses, each labelled with its utility.">
        <div className="flex flex-col gap-2">
          {TYPE_SCALE.map((item) => (
            <div key={item.className} className="flex flex-wrap items-baseline gap-3">
              <code className="w-20 shrink-0 text-xs text-agent-ink-tertiary">{item.label}</code>
              <p className={`${item.className} text-agent-ink-primary`}>
                The quick brown fox jumps over the lazy dog.
              </p>
            </div>
          ))}
        </div>
      </Demo>

      <Demo
        title="Radii"
        note={`--radius resolves to ${radius || "the stylesheet value"}; sm, md and lg derive from it.`}
      >
        <div className="flex flex-wrap items-end gap-3">
          {RADII.map((item) => (
            <div key={item.className} className="flex flex-col items-center gap-1">
              <span
                className={`size-14 border border-agent-line-default bg-agent-surface-raised ${item.className}`}
              />
              <code className="text-xs text-agent-ink-tertiary">{item.label}</code>
            </div>
          ))}
        </div>
      </Demo>
    </Section>
  );
}

/* ══ Primitives ═══════════════════════════════════════════════════════════════ */

const BUTTON_VARIANTS = ["primary", "secondary", "ghost", "danger", "link"] as const;
const BUTTON_SIZES = ["sm", "md", "icon"] as const;
const BADGE_TONES = ["neutral", "info", "success", "warn", "danger", "attention"] as const;
const STATUSES = ["online", "busy", "attention", "error", "offline", "paused"] as const;

const TAB_ITEMS: TabItem[] = [
  { id: "overview", label: "Overview" },
  { id: "runs", label: "Runs", count: 3 },
  { id: "settings", label: "Settings" },
];

function PrimitivesSection(): React.ReactElement {
  const [tab, setTab] = React.useState("overview");
  const [query, setQuery] = React.useState("");
  const [dialogOpen, setDialogOpen] = React.useState(false);
  const [confirmOpen, setConfirmOpen] = React.useState(false);
  const [sheetOpen, setSheetOpen] = React.useState(false);

  return (
    <Section
      id="primitives"
      title="Primitives"
      description="The shared building blocks from components/primitives, in every variant they declare."
    >
      <Demo title="Button" note="Every variant and size, plus the loading and disabled states.">
        <div className="flex flex-wrap items-center gap-2">
          {BUTTON_VARIANTS.map((variant) => (
            <Button key={variant} variant={variant}>
              {variant}
            </Button>
          ))}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {BUTTON_SIZES.map((size) =>
            size === "icon" ? (
              <Button key={size} size="icon" aria-label="Add item">
                <Plus aria-hidden="true" className="size-4" />
              </Button>
            ) : (
              <Button key={size} size={size}>
                {size === "sm" ? "Small" : "Medium"}
              </Button>
            ),
          )}
          <Button loading>Saving</Button>
          <Button disabled>Disabled</Button>
        </div>
      </Demo>

      <Demo title="Badge" note="Every tone. The tone colours the border; the label stays readable ink.">
        <div className="flex flex-wrap items-center gap-2">
          {BADGE_TONES.map((tone) => (
            <Badge key={tone} tone={tone}>
              {tone}
            </Badge>
          ))}
        </div>
      </Demo>

      <Demo title="StatusDot" note="Every status. The name is exposed to assistive technology, never colour alone.">
        <div className="flex flex-wrap items-center gap-3">
          {STATUSES.map((status) => (
            <span
              key={status}
              className="inline-flex items-center gap-1.5 text-xs text-agent-ink-secondary"
            >
              <StatusDot status={status} /> {status}
            </span>
          ))}
        </div>
      </Demo>

      <Demo title="StatusBadge" note="A reported status and the honest unreported state.">
        <div className="flex flex-wrap items-center gap-2">
          <StatusBadge status="attention" />
          <StatusBadge status={null} />
        </div>
      </Demo>

      <Demo title="Tabs" note="A roving tab stop; arrow keys, Home and End move inside the strip.">
        <Tabs label="Primitive tabs" items={TAB_ITEMS} value={tab} onChange={(id) => setTab(id)} />
        <p className="text-xs text-agent-ink-secondary">Selected tab: {tab}</p>
      </Demo>

      <Demo title="Toolbar" note="Named start and end slots around a flexible content row.">
        <Toolbar
          className="w-full rounded-xl border border-agent-line-subtle bg-agent-surface-raised p-2"
          start={
            <>
              <Button size="sm" variant="secondary">
                Filter
              </Button>
              <Button size="sm" variant="ghost">
                Sort
              </Button>
            </>
          }
          end={<Button size="sm">New</Button>}
        >
          <span className="text-xs text-agent-ink-secondary">Content slot</span>
        </Toolbar>
      </Demo>

      <Demo title="SearchField" note="A named field with one clear affordance; Escape clears it.">
        <SearchField
          label="Search the catalog"
          placeholder="Type to search…"
          className="w-full max-w-sm"
          value={query}
          onChange={(value) => setQuery(value)}
        />
        <p className="text-xs text-agent-ink-secondary">Query: {query || "(empty)"}</p>
      </Demo>

      <Demo
        title="Dialog, ConfirmDialog and Sheet"
        note="Each trigger opens its overlay from local state; Escape and the backdrop close it."
      >
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="secondary" onClick={() => setDialogOpen(true)}>
            Open dialog
          </Button>
          <Button variant="secondary" onClick={() => setConfirmOpen(true)}>
            Open confirm dialog
          </Button>
          <Button variant="secondary" onClick={() => setSheetOpen(true)}>
            Open sheet
          </Button>
        </div>

        <Dialog
          open={dialogOpen}
          onClose={() => setDialogOpen(false)}
          title="Sample dialog"
          description="A centred modal with a footer action."
          footer={<Button onClick={() => setDialogOpen(false)}>Done</Button>}
        >
          <p className="text-sm text-agent-ink-secondary">
            The dialog owns its focus trap, scroll lock and backdrop dismissal.
          </p>
        </Dialog>

        <ConfirmDialog
          open={confirmOpen}
          onCancel={() => setConfirmOpen(false)}
          onConfirm={() => setConfirmOpen(false)}
          title="Archive this item?"
          description="The item moves to the archive; it is not deleted."
          confirmLabel="Archive"
          destructive
        />

        <Sheet
          open={sheetOpen}
          onClose={() => setSheetOpen(false)}
          title="Sample sheet"
          footer={<Button onClick={() => setSheetOpen(false)}>Close sheet</Button>}
        >
          <p className="text-sm text-agent-ink-secondary">
            An edge-anchored panel for secondary work that should not leave the page.
          </p>
        </Sheet>
      </Demo>
    </Section>
  );
}

/* ══ Patterns ═════════════════════════════════════════════════════════════════ */

const PAGE_TAB_ITEMS: PageTabItem[] = [
  { id: "agents", label: "Agents", count: 5 },
  { id: "machines", label: "Machines", count: 2 },
  { id: "attention", label: "Attention", count: null },
  { id: "archived", label: "Archived", disabled: true },
];

const SAMPLE_PROJECTS = [
  { id: "atlas", name: "Atlas", summary: "Workspace orchestration" },
  { id: "forge", name: "Forge", summary: "Build and release" },
  { id: "sentinel", name: "Sentinel", summary: "Runtime supervision" },
];

interface SampleRow {
  id: string;
  agent: string;
  status: "online" | "paused";
}

const SAMPLE_ROWS: SampleRow[] = [
  { id: "atlas", agent: "Atlas", status: "online" },
  { id: "forge", agent: "Forge", status: "paused" },
  { id: "sentinel", agent: "Sentinel", status: "online" },
];

const SAMPLE_COLUMNS: DataColumn<SampleRow>[] = [
  { id: "agent", header: "Agent", cell: (row) => row.agent },
  { id: "status", header: "Status", cell: (row) => <StatusBadge status={row.status} /> },
];

const ATTENTION_ITEMS: AttentionItem[] = [
  {
    id: "approval-1",
    kind: "approval",
    title: "Approve the deploy plan",
    detail: "Three environments are queued.",
    at: "2026-12-09T18:04:00Z",
  },
  {
    id: "input-1",
    kind: "input",
    title: "Name the new agent",
    detail: "The roster needs a display name.",
  },
  {
    id: "failure-1",
    kind: "failure",
    title: "Memory sync failed",
    detail: "The store refused the write.",
  },
  { id: "running-1", kind: "running", title: "Nightly audit is running" },
  { id: "unread-1", kind: "unread", title: "Three replies in #general" },
];

function PatternsSection(): React.ReactElement {
  const [pageTab, setPageTab] = React.useState("agents");
  const [selectedProject, setSelectedProject] = React.useState<string | null>(null);
  const selected =
    SAMPLE_PROJECTS.find((project) => project.id === selectedProject) ?? null;

  return (
    <Section
      id="patterns"
      title="Patterns"
      description="The page-level compositions from components/patterns, shown in the states their contracts distinguish."
    >
      <Demo
        title="PageHeader"
        note="This page's own header at the top: eyebrow, title, description and badge. It owns the catalog's single h1, so it is not rendered a second time here."
      >
        <p className="text-sm text-agent-ink-secondary">
          Scroll to the top of this page to see it.
        </p>
      </Demo>

      <Demo title="PageTabs" note="The underline and segmented variants sharing one selection.">
        <div className="flex flex-col gap-3">
          <PageTabs
            aria-label="Sample page tabs"
            items={PAGE_TAB_ITEMS}
            value={pageTab}
            onChange={(id) => setPageTab(id)}
          />
          <PageTabs
            aria-label="Sample segmented page tabs"
            variant="segmented"
            items={PAGE_TAB_ITEMS}
            value={pageTab}
            onChange={(id) => setPageTab(id)}
          />
          <p className="text-xs text-agent-ink-secondary">Selected page tab: {pageTab}</p>
        </div>
      </Demo>

      <Demo title="MasterDetail" note="A list, a detail pane, and the empty state before a selection.">
        <div className="w-full min-h-64 rounded-xl border border-agent-line-subtle bg-agent-surface-canvas p-3">
          <MasterDetail
            listLabel="Sample projects"
            list={
              <ul className="flex flex-col gap-1">
                {SAMPLE_PROJECTS.map((project) => (
                  <li key={project.id}>
                    <button
                      type="button"
                      onClick={() => setSelectedProject(project.id)}
                      aria-pressed={selectedProject === project.id}
                      className="w-full rounded-lg px-3 py-2 text-left text-sm text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary aria-pressed:bg-agent-surface-raised aria-pressed:text-agent-ink-primary"
                    >
                      {project.name}
                      <span className="block text-xs text-agent-ink-tertiary">
                        {project.summary}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            }
            detail={
              selected ? (
                <div className="rounded-xl border border-agent-line-subtle bg-agent-surface-panel p-4">
                  <h4 className="text-sm font-semibold text-agent-ink-primary">
                    {selected.name}
                  </h4>
                  <p className="mt-1 text-xs text-agent-ink-secondary">{selected.summary}</p>
                </div>
              ) : null
            }
            empty={
              <p className="px-3 py-4 text-sm text-agent-ink-secondary">
                Select a project to see its detail.
              </p>
            }
          />
        </div>
      </Demo>

      <Demo title="SettingsCard / SettingsRow" note="A titled section whose card divides the rows.">
        <div className="w-full max-w-xl">
          <SettingsCard
            title="Sample settings"
            description="Rows are separated by the card, not by each row."
            footer={
              <Button size="sm" variant="secondary">
                Save
              </Button>
            }
          >
            <SettingsRow label="Theme" description="Follows the workspace preference.">
              <Badge tone="info">System</Badge>
            </SettingsRow>
            <SettingsRow label="Notifications" description="Only what needs a human.">
              <Button size="sm" variant="secondary">
                Manage
              </Button>
            </SettingsRow>
          </SettingsCard>
        </div>
      </Demo>

      <Demo
        title="AttentionList"
        note="Items in priority order, and the empty state that says what is true."
      >
        <div className="w-full max-w-xl">
          <AttentionList items={ATTENTION_ITEMS} />
        </div>
        <div className="w-full max-w-xl">
          <AttentionList items={[]} empty="Nothing needs attention right now." />
        </div>
      </Demo>

      <Demo
        title="DataTablePage"
        note="The body is one ordered decision: error, then loading, then empty, then rows."
      >
        <div className="flex w-full flex-col gap-3">
          <DataTablePage
            caption="Agents · rows"
            columns={SAMPLE_COLUMNS}
            rows={SAMPLE_ROWS}
            rowKey={(row) => row.id}
            empty={<p>No agents are registered.</p>}
          />
          <DataTablePage
            caption="Agents · empty"
            columns={SAMPLE_COLUMNS}
            rows={[]}
            rowKey={(row) => row.id}
            empty={<p>No agents are registered.</p>}
          />
          <DataTablePage
            caption="Agents · loading"
            columns={SAMPLE_COLUMNS}
            rows={[]}
            rowKey={(row) => row.id}
            empty={<p>No agents are registered.</p>}
            loading
          />
          <DataTablePage
            caption="Agents · error"
            columns={SAMPLE_COLUMNS}
            rows={[]}
            rowKey={(row) => row.id}
            empty={<p>No agents are registered.</p>}
            error="The roster read failed (HTTP 503)."
          />
        </div>
      </Demo>

      <Demo
        title="StateBoundary"
        note="Error, loading, empty and ready - checked in that order, so a failure never reads as empty."
      >
        <div className="flex w-full flex-col gap-2">
          <StateBoundary error="The read failed (HTTP 503).">
            <p className="text-sm text-agent-ink-primary">Content hidden by the error state.</p>
          </StateBoundary>
          <StateBoundary loading>
            <p className="text-sm text-agent-ink-primary">Content hidden by the loading state.</p>
          </StateBoundary>
          <StateBoundary
            empty
            emptyState={<p className="text-sm text-agent-ink-secondary">Nothing here yet.</p>}
          >
            <p className="text-sm text-agent-ink-primary">Content hidden by the empty state.</p>
          </StateBoundary>
          <StateBoundary>
            <div className="rounded-xl border border-agent-line-subtle bg-agent-surface-panel px-4 py-3 text-sm text-agent-ink-primary">
              Ready content.
            </div>
          </StateBoundary>
        </div>
      </Demo>
    </Section>
  );
}

/* ══ Agent primitives ═════════════════════════════════════════════════════════ */

const AGENT_STATUSES: AgentStatus[] = [
  "online",
  "busy",
  "attention",
  "error",
  "offline",
  "paused",
];

const REPORTED_AGENT: AgentRosterItem = {
  name: "atlas",
  displayName: "Atlas",
  title: "Workspace orchestrator",
  description: "Keeps the fleet on task and escalates what needs a human.",
  avatar: null,
  status: "online",
  statusReported: true,
  machine: "studio-01",
  sectionId: "core",
  hidden: false,
  pinned: true,
  isDefault: true,
  sortOrder: 1,
  unreadCount: 4,
  attentionKind: "approval",
  lastActive: "2026-12-09T18:04:00Z",
};

// The honest row: the status source is unreachable, so the last-known status
// is not presented as live, and a null unread count renders no badge at all.
const UNREPORTED_AGENT: AgentRosterItem = {
  ...REPORTED_AGENT,
  name: "grey",
  displayName: "Grey",
  title: null,
  description: "Its status source is unreachable, so nothing is claimed.",
  status: "offline",
  statusReported: false,
  machine: null,
  pinned: false,
  isDefault: false,
  sortOrder: 2,
  unreadCount: null,
  attentionKind: null,
  lastActive: null,
};

function AgentPrimitivesSection(): React.ReactElement {
  const [lastAction, setLastAction] = React.useState("No action yet.");
  const [machineOpen, setMachineOpen] = React.useState(true);

  return (
    <Section
      id="agent-primitives"
      title="Agent primitives"
      description="The roster vocabulary from types/agents, including the unreported states it exists for."
    >
      <Demo title="AgentAvatar" note="Sizes sm, md and lg; the accent ring is stable per name.">
        <div className="flex flex-wrap items-center gap-3">
          <AgentAvatar name="Atlas" size="sm" />
          <AgentAvatar name="Atlas" size="md" />
          <AgentAvatar name="Atlas" size="lg" />
          <AgentAvatar name="Grey" size="md" label="Grey (unreported)" />
        </div>
      </Demo>

      <Demo
        title="StatusDot"
        note="Every status, plus the unreported wording a stale roster entry uses."
      >
        <div className="flex flex-wrap items-center gap-3">
          {AGENT_STATUSES.map((status) => (
            <span
              key={status}
              className="inline-flex items-center gap-1.5 text-xs text-agent-ink-secondary"
            >
              <AgentStatusDot status={status} /> {status}
            </span>
          ))}
          <span className="inline-flex items-center gap-1.5 text-xs text-agent-ink-secondary">
            <AgentStatusDot status="offline" label="Status not reported" /> unreported
          </span>
        </div>
      </Demo>

      <Demo
        title="AttentionBadge"
        note="Counts abbreviate above 99; a zero count renders nothing at all."
      >
        <div className="flex flex-wrap items-center gap-2">
          <AttentionBadge count={3} kind="approval" />
          <AttentionBadge count={120} kind="input" />
          <span className="text-xs text-agent-ink-secondary">count 0 renders nothing:</span>
          <AttentionBadge count={0} />
        </div>
      </Demo>

      <Demo
        title="AgentCard"
        note="A reported row with unread attention, and an unreported row with a null unread count."
      >
        <div className="flex w-full max-w-xl flex-col gap-2">
          <AgentCard
            agent={REPORTED_AGENT}
            onOpen={(agent) => setLastAction(`opened ${agent.name}`)}
            onMenu={(agent) => setLastAction(`menu for ${agent.name}`)}
          />
          <AgentCard
            agent={UNREPORTED_AGENT}
            onOpen={(agent) => setLastAction(`opened ${agent.name}`)}
          />
          <p className="text-xs text-agent-ink-secondary">{lastAction}</p>
        </div>
      </Demo>

      <Demo title="MachineGroup" note="A disclosure grouping the agents that share one machine.">
        <div className="w-full max-w-xl">
          <MachineGroup
            name="studio-01"
            status="online"
            count={2}
            collapsed={!machineOpen}
            onToggle={() => setMachineOpen((open) => !open)}
          >
            <div className="flex items-center gap-2 px-2 py-1 text-sm text-agent-ink-primary">
              <AgentAvatar name="Atlas" size="sm" /> Atlas
            </div>
            <div className="flex items-center gap-2 px-2 py-1 text-sm text-agent-ink-primary">
              <AgentAvatar name="Grey" size="sm" /> Grey
            </div>
          </MachineGroup>
        </div>
      </Demo>
    </Section>
  );
}

/* ══ The catalog page ═════════════════════════════════════════════════════════ */

/**
 * The /design-system route.
 *
 * Deliberately outside the workspace shell: it is a reference page, not a
 * workspace view, and it must not mount the chat/composer tree. It reads no
 * backend data - every demo below is local state - so it renders the same in
 * any session.
 */
export function DesignSystemView(): React.ReactElement {
  return (
    <div className="min-h-screen bg-agent-surface-canvas text-agent-ink-primary">
      <div className="mx-auto flex max-w-7xl flex-col gap-6 px-4 py-6 md:px-6">
        <PageHeader
          eyebrow="Pattern demo · PageHeader"
          title="Design system"
          description="Every primitive, page pattern, shared agent primitive and token in one catalog. Everything below is a local demo - this route reads nothing from the backend."
          badge={<Badge tone="info">catalog</Badge>}
        />

        <div className="flex flex-col gap-6 lg:flex-row lg:items-start lg:gap-8">
          <nav
            aria-label="Catalog sections"
            className="lg:sticky lg:top-6 lg:w-56 lg:shrink-0"
          >
            <div className="rounded-2xl border border-agent-line-subtle bg-agent-surface-panel p-3">
              <p className="px-2 pb-1 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary">
                On this page
              </p>
              <ul className="flex flex-wrap gap-1 lg:flex-col">
                {SECTION_INDEX.map((section) => (
                  <li key={section.id}>
                    <a
                      href={`#${section.id}`}
                      className="block rounded-lg px-2 py-1.5 text-sm text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
                    >
                      {section.label}
                    </a>
                  </li>
                ))}
              </ul>
            </div>
          </nav>

          <main className="flex min-w-0 flex-1 flex-col gap-10">
            <TokensSection />
            <PrimitivesSection />
            <PatternsSection />
            <AgentPrimitivesSection />
          </main>
        </div>
      </div>
    </div>
  );
}
