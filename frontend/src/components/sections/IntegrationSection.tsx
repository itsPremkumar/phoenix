"use client";
import { Blocks, Bus, Cpu, Layers, Plug, Puzzle, Radio, RefreshCw, Route } from "lucide-react";
import type React from "react";
import { useCallback, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { usePendingFeedback } from "@/components/hooks/use-pending-feedback";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { Badge, Btn, EmptyState, Notice, SkeletonList } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  type AutonomyLoopStatus,
  type ClassCoverage,
  fetchIntegrationHealth,
  fetchPluginInventory,
  type IntegrationHealth,
  type PluginInventory,
  type PluginInventoryItem,
} from "@/lib/integration";
import { useNoticeTimer } from "@/lib/use-notice";
import { SectionTabPanel } from "./SectionTabPanel";
import { buildSectionTabItems, sectionTabLabel, selectSectionTab } from "./section-helpers";

const SECTION_ICONS: Record<string, React.ReactNode> = {
  tools: <Blocks className="size-3.5" />,
  routers: <Route className="size-3.5" />,
  middlewares: <Layers className="size-3.5" />,
  loops: <Radio className="size-3.5" />,
};

/**
 * "Wired" is a manifest fact, not a health claim.
 *
 * The card used to render a green "complete" badge whenever `wired === total`,
 * which for `loops` reads as "all eight background loops are running". On the
 * measured deployment all eight are `enabled: false` — the supervisor has
 * started, registered every loop, and switched every one of them off. The badge
 * therefore names the claim it can actually support, and the caller adds the
 * runtime cross-reference.
 */
function CoverageCard(props: { name: string; cov: ClassCoverage; runtimeNote?: React.ReactNode }) {
  const { name, cov, runtimeNote } = props;
  const pct = cov.total > 0 ? Math.round((cov.wired / cov.total) * 100) : 0;
  const complete = cov.total > 0 && cov.wired === cov.total;
  return (
    <div className="rounded-xl border border-border bg-card p-3">
      <div className="flex items-center gap-1.5 text-xs font-semibold capitalize">
        {SECTION_ICONS[name] ?? <Plug className="size-3.5" />}
        {name}
      </div>
      <div className="mt-2 flex items-baseline gap-1.5">
        <span
          className={`text-lg font-bold ${complete ? "text-agent-status-online" : "text-foreground"}`}
        >
          {cov.wired}
        </span>
        <span className="text-xs text-muted-foreground">/ {cov.total} wired</span>
        {complete && <Badge tone="green">fully wired</Badge>}
      </div>
      {cov.total === 0 ? (
        // A zero denominator is not information: 0/0 would read as "nothing is
        // wired" when the manifest declared nothing to wire.
        <div className="mt-2 text-xs text-muted-foreground">
          No entries of this class are declared by the manifest.
        </div>
      ) : (
        <>
          <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-muted" aria-hidden="true">
            <div
              className={`h-full rounded-full ${complete ? "bg-agent-status-online" : "bg-primary"}`}
              style={{ width: `${pct}%` }}
            />
          </div>
          <progress
            className="sr-only"
            value={pct}
            max={100}
            aria-label={`${cov.wired} of ${cov.total} ${name} declared by the manifest are wired`}
          />
        </>
      )}
      {runtimeNote && <div className="mt-1.5 text-xs text-muted-foreground">{runtimeNote}</div>}
      {(cov.intentionally_unwired > 0 || cov.excluded > 0) && (
        <div className="mt-1.5 text-xs text-muted-foreground">
          {cov.intentionally_unwired > 0 && (
            <span>{cov.intentionally_unwired} intentionally unwired </span>
          )}
          {cov.excluded > 0 && <span>{cov.excluded} excluded</span>}
        </div>
      )}
    </div>
  );
}

/**
 * How a loop's counters are worded.
 *
 * `null` never renders as `0`. A loop that has genuinely never run reports
 * `runs: 0` and `last_run_at: 0` from the server, and those read as "0 runs /
 * never" rather than as a missing reading, because the server did measure them.
 * A `null` means the build did not report the field, which is a different claim.
 */
function counter(value: number | null, unit: string): string {
  if (value === null) return `no ${unit} reported`;
  if (value === 0) return `0 ${unit}`;
  return `${value.toLocaleString()} ${unit}`;
}

function secondsSince(epochSeconds: number | null): string {
  if (epochSeconds === null) return "last run not reported";
  if (epochSeconds <= 0) return "never run";
  const delta = Math.max(0, Math.round(Date.now() / 1000 - epochSeconds));
  if (delta < 60) return `last run ${delta}s ago`;
  if (delta < 3600) return `last run ${Math.round(delta / 60)}m ago`;
  if (delta < 86400) return `last run ${Math.round(delta / 3600)}h ago`;
  return `last run ${Math.round(delta / 86400)}d ago`;
}

export function AutonomyLoopRow({ loop }: { loop: AutonomyLoopStatus }) {
  // A loop that is switched off must read as off, with the reason it is off.
  // "Enabled in config" is a different fact from "has run since start".
  const state = !loop.enabled
    ? "disabled in config"
    : loop.parked
      ? `parked${loop.park_reason ? `: ${loop.park_reason}` : ""}`
      : loop.running
        ? "running now"
        : loop.task_alive
          ? "idle, task alive"
          : "idle";
  const tone = !loop.enabled || loop.parked ? "gray" : loop.running ? "green" : undefined;
  return (
    <li className="rounded-xl border border-border/60 bg-card p-2.5" data-autonomy-loop={loop.id}>
      <div className="flex items-center gap-1.5 flex-wrap">
        <Cpu className="size-3.5 text-muted-foreground" />
        <span className="text-xs font-semibold font-mono">{loop.id}</span>
        <Badge tone={tone}>{state}</Badge>
        <span className="text-xs text-muted-foreground ml-auto">
          {counter(loop.runs, "runs")} · {counter(loop.failures, "failures")} ·{" "}
          {secondsSince(loop.last_run_at)}
        </span>
      </div>
      {loop.description && (
        <div className="mt-1 text-xs text-muted-foreground">{loop.description}</div>
      )}
      {loop.last_error && (
        <div className="mt-1 text-xs text-destructive break-all">last error: {loop.last_error}</div>
      )}
      {loop.last_summary && (
        <div className="mt-1 text-xs text-muted-foreground break-all">
          last summary: {loop.last_summary}
        </div>
      )}
    </li>
  );
}

export function AutonomyPanel({ health }: { health: IntegrationHealth }) {
  const { autonomy, event_bus: bus, peer_network: peers } = health;
  if (!autonomy.reported) {
    return (
      <div className="rounded-xl border border-border/60 p-3 text-xs text-muted-foreground">
        Autonomy supervisor state was not reported by <code>GET /api/ops/integration-health</code> —
        this is an unmeasured reading, not an idle supervisor. The manifest coverage is a separate,
        declared fact.
      </div>
    );
  }
  const enabled = autonomy.loops.filter((l) => l.enabled).length;
  const parked = autonomy.loops.filter((l) => l.parked);
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <Badge tone={autonomy.enabled ? "green" : "gray"}>
          supervisor{" "}
          {autonomy.enabled === null
            ? "state not reported"
            : autonomy.enabled
              ? "enabled"
              : "disabled"}
        </Badge>
        <Badge tone={enabled === autonomy.loops.length && enabled > 0 ? "green" : "gray"}>
          {autonomy.loops.length === 0
            ? "no loops"
            : `${enabled}/${autonomy.loops.length} loops enabled`}
        </Badge>
        {parked.length > 0 && <Badge tone="amber">{parked.length} parked</Badge>}
        <span className="text-muted-foreground">
          started{" "}
          {autonomy.started_at === null
            ? "not reported"
            : secondsSince(autonomy.started_at).replace("last run ", "")}
        </span>
      </div>
      {autonomy.loops.length === 0 ? (
        <EmptyState
          title="No autonomy loops reported"
          hint="The supervisor answered and listed no loops — a real answer, not a missing measurement."
        />
      ) : (
        <ul className="space-y-1.5">
          {autonomy.loops.map((loop) => (
            <AutonomyLoopRow key={loop.id} loop={loop} />
          ))}
        </ul>
      )}
      <div className="flex flex-wrap items-center gap-2 rounded-xl border border-border/60 p-2.5 text-xs">
        <Bus className="size-3.5 text-muted-foreground" />
        <span className="font-semibold">Event bus</span>
        {!bus.reported ? (
          <span className="text-muted-foreground">state not reported</span>
        ) : (
          <>
            <Badge tone={bus.enabled ? "green" : "gray"}>
              {bus.enabled ? "enabled" : "disabled"}
            </Badge>
            <span className="text-muted-foreground">
              {counter(bus.published, "events published")} · {counter(bus.dropped_total, "dropped")}{" "}
              · {counter(bus.subscribers, "subscribers")}
            </span>
          </>
        )}
        <span className="text-muted-foreground">
          peer network{" "}
          {peers.reported ? (peers.enabled ? "enabled" : "disabled") : "state not reported"}
        </span>
      </div>
    </div>
  );
}

export function UnwiredBadge(props: { manifestFound: boolean | null; count: number }) {
  const { manifestFound, count } = props;
  // With no readable manifest the Gateway reports `coverage: {}` and
  // `unwired: []` (backend/Dockerfile:80; backend/tests/
  // test_feature_manifest_deployment.py:9), so an empty list here means
  // "nothing was diffed", not "everything is wired". Green on that is a
  // fabricated all-clear for a measurement that was never taken. `null` is
  // stronger still: the endpoint did not report a manifest read at all.
  if (manifestFound !== true) return <Badge tone="gray">unwired unknown</Badge>;
  return count === 0 ? (
    <Badge tone="green">no unwired entries</Badge>
  ) : (
    <Badge tone="amber">{count} unwired</Badge>
  );
}

function pluginStateTone(state: string): "green" | "red" | "gray" | undefined {
  switch (state) {
    case "active":
      return "green";
    case "failed":
      return "red";
    case "disabled":
    case "stopped":
      return "gray";
    default:
      return undefined;
  }
}

export function PluginInventoryRows({ inventory }: { inventory: PluginInventory }) {
  if (inventory.plugins.length === 0) {
    return (
      <EmptyState
        title="No plugins"
        hint="The host answered with an empty inventory - a measured zero, not a failed read."
      />
    );
  }
  return (
    <ul className="mt-2 space-y-1.5" data-plugin-inventory>
      {inventory.plugins.map((plugin) => (
        <PluginInventoryRow
          key={plugin.id}
          plugin={plugin}
          healthReported={inventory.health_reported}
        />
      ))}
    </ul>
  );
}

function PluginInventoryRow({
  plugin,
  healthReported,
}: {
  plugin: PluginInventoryItem;
  healthReported: boolean;
}) {
  const health = plugin.health;
  const healthApplicable = plugin.state === "active";
  return (
    <li className="rounded-xl border border-border bg-card p-2.5" data-plugin-id={plugin.id}>
      <div className="flex flex-wrap items-center gap-1.5">
        <Puzzle className="size-3.5 text-muted-foreground" />
        <span className="text-xs font-semibold font-mono">{plugin.id}</span>
        <Badge tone={pluginStateTone(plugin.state)}>{plugin.state}</Badge>
        <span className="text-xs text-muted-foreground">v{plugin.version}</span>
        {plugin.category && (
          <span className="text-xs px-1.5 py-0.5 rounded-full bg-muted text-muted-foreground">
            {plugin.category.category}/{plugin.category.subcategory}
          </span>
        )}
        {healthReported && health && (
          <Badge tone={health.healthy ? "green" : "red"}>
            {health.healthy ? "healthy" : "unhealthy"}
          </Badge>
        )}
        {healthReported && !health && (
          <Badge tone="gray">
            {healthApplicable ? "health not reported" : "health not applicable"}
          </Badge>
        )}
        {!healthReported && <Badge tone="gray">health unavailable</Badge>}
      </div>
      {/* The payload requires these lists, so an empty array is a measured
          "none", not a missing reading - "none reported" would claim the
          server said nothing when it said there are none. */}
      <div className="mt-1 text-xs text-muted-foreground break-words">
        Depends on: {plugin.dependencies.length ? plugin.dependencies.join(", ") : "none"}
      </div>
      <div className="text-xs text-muted-foreground break-words">
        Capabilities: {plugin.capabilities.length ? plugin.capabilities.join(", ") : "none"}
      </div>
      <div className="text-xs text-muted-foreground break-words">
        Permissions requested:{" "}
        {plugin.requested_permissions.length ? plugin.requested_permissions.join(", ") : "none"}
        {" · "}granted:{" "}
        {plugin.granted_permissions.length ? plugin.granted_permissions.join(", ") : "none"}
      </div>
      {plugin.failure_reason && (
        <div className="mt-1 text-xs text-destructive break-all">
          Failure: {plugin.failure_reason}
        </div>
      )}
      {health && !health.healthy && health.message && (
        <div className="mt-1 text-xs text-destructive break-all">Health: {health.message}</div>
      )}
    </li>
  );
}

/**
 * The plugin inventory is its own read, so it keeps its own loading, error and
 * empty state: a failed health read above never blanks it, and its refresh
 * never reloads the wiring picture.
 */
function PluginInventoryPanel() {
  const [inventory, setInventory] = useState<PluginInventory | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    setInventory(null);
    try {
      setInventory(await fetchPluginInventory());
    } catch (cause) {
      setError(errMsg(cause));
    } finally {
      setLoading(false);
    }
  }, []);
  useInitialLoad(load);

  return (
    <SettingsCard
      title="Plugin inventory"
      description="Backend-reported lifecycle state, category, dependencies, capabilities, permissions, and live health."
      footer={
        <div className="flex justify-end">
          <Btn
            onClick={() => {
              void load();
            }}
            disabled={loading}
          >
            <RefreshCw className="size-3.5" /> Refresh plugins
          </Btn>
        </div>
      }
    >
      <div className="py-3">
        <StateBoundary
          loading={loading && inventory === null}
          error={error}
          onRetry={() => {
            void load();
          }}
          skeleton={<SkeletonList rows={3} />}
        >
          {inventory !== null && <PluginInventoryRows inventory={inventory} />}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}

/** The page's real domains: the manifest, the runtime, the capability registry, the plugins. */
type IntegrationTab = "coverage" | "runtime" | "capabilities" | "plugins";

const INTEGRATION_TABS: ReadonlyArray<{ id: IntegrationTab; label: string }> = [
  { id: "coverage", label: "Manifest coverage" },
  { id: "runtime", label: "Autonomy & event bus" },
  { id: "capabilities", label: "Opt-in capabilities" },
  { id: "plugins", label: "Plugins" },
];

/** The one label source: the tab strip and each panel's `aria-label` read it. */
function integrationTabLabel(id: IntegrationTab): string {
  return sectionTabLabel(INTEGRATION_TABS, id);
}

function kindFilterButtonClass(active: boolean, extra = ""): string {
  return `px-2 py-0.5 rounded-lg text-xs font-semibold ${extra}${
    active
      ? "bg-primary text-primary-foreground"
      : "bg-muted text-muted-foreground hover:text-foreground"
  }`.trim();
}

/** How the loops card cross-references manifest wiring against the runtime. */
function loopRuntimeNote(health: IntegrationHealth): string {
  if (!health.autonomy.reported) return "runtime state not reported by the Gateway";
  if (health.autonomy.loops.length === 0) return "no loops reported at runtime";
  return `${health.autonomy.loops.filter((l) => l.enabled).length}/${health.autonomy.loops.length} enabled at runtime`;
}

/**
 * The Manifest-coverage tab's count.
 *
 * `null` when the endpoint sent no coverage block: the Rust host's plugin-row
 * answer carries none, and counting its absent block as 0 would render an
 * unmeasured "(0)" beside the tab.
 */
export function coverageTabCount(health: IntegrationHealth | null): number | null {
  if (health === null || !health.coverage_reported) return null;
  return Object.keys(health.coverage).length;
}

/**
 * The "Capabilities" row's words.
 *
 * A ratio only when a capability catalog was actually reported; otherwise the
 * row says so instead of claiming "0/0 enabled" for a catalog that never
 * arrived.
 */
export function capabilitySummary(health: IntegrationHealth): string {
  if (!health.capabilities_reported) return "not reported";
  const enabled = health.capabilities.filter((capability) => capability.enabled).length;
  return `${enabled}/${health.capabilities.length} enabled`;
}

export function IntegrationSection() {
  const [health, setHealth] = useState<IntegrationHealth | null>(null);
  const [loading, setLoading, error, setError, notice, setNotice] = usePendingFeedback(true);
  const [kindFilter, setKindFilter] = useState<string>("all");
  const [tab, setTab] = useState<IntegrationTab>("coverage");

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setHealth(await fetchIntegrationHealth());
    } catch (cause) {
      setError(errMsg(cause));
    } finally {
      setLoading(false);
    }
  }, [setError, setLoading]);

  useInitialLoad(load);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const caps = health?.capabilities ?? [];
  const capabilitiesReported = health?.capabilities_reported ?? false;
  const kinds = Array.from(new Set(caps.map((c) => c.kind))).sort();
  const shown = kindFilter === "all" ? caps : caps.filter((c) => c.kind === kindFilter);

  /* A count appears only when its read actually answered: an absent list is not
     a count of zero. Plugins own their read inside the panel, so their tab has
     no page-level count. */
  const tabItems = buildSectionTabItems(INTEGRATION_TABS, {
    coverage: coverageTabCount(health),
    runtime: health === null || !health.autonomy.reported ? null : health.autonomy.loops.length,
    capabilities: health === null || !health.capabilities_reported ? null : caps.length,
    plugins: null,
  });

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => selectSectionTab(INTEGRATION_TABS, id, setTab);

  const retry = () => {
    void load();
  };

  /*
   * One health read feeds three domains, so each domain gets the same four
   * honest states rather than one page-wide early return. The error keeps the
   * server's own sentence; a refresh failure still replaces the stale reading,
   * exactly as the single-page version did.
   */
  const healthBoundary = (children: React.ReactNode, skeletonRows: number) => (
    <StateBoundary
      loading={loading && health === null}
      error={error}
      onRetry={retry}
      skeleton={<SkeletonList rows={skeletonRows} />}
    >
      {health !== null ? children : null}
    </StateBoundary>
  );

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto px-4 sm:px-6 py-5 w-full">
      <div className="max-w-6xl mx-auto space-y-4">
        <PageHeader
          title="Integration"
          description="Every capability Phoenix ships and whether it is actually wired: manifest coverage, autonomy loops, the event bus, and opt-in subsystems."
          actions={
            <Btn
              onClick={() => {
                void load();
                flash("Refreshed.");
              }}
            >
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Integration domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              variant="underline"
            />
          }
        />

        {notice && <Notice message={notice} />}

        {/* ── Manifest coverage ─────────────────────────────────────────── */}
        <SectionTabPanel
          label={integrationTabLabel("coverage")}
          active={tab === "coverage"}
          className="space-y-4"
        >
          {healthBoundary(
            health !== null && (
              <>
                <SettingsCard
                  title="Manifest coverage"
                  description="Declared by the feature manifest and wired into this build, per class. A wired count is a manifest fact, not a health claim."
                >
                  <div className="py-3">
                    {Object.keys(health.coverage).length === 0 ? (
                      <EmptyState
                        title="No coverage reported"
                        hint={
                          !health.coverage_reported
                            ? "The endpoint sent no manifest coverage block, so no coverage class was measured."
                            : health.manifest_found === true
                              ? "The manifest declares no classes to cover."
                              : "The Gateway returned no coverage classes; with no readable manifest there is nothing to diff."
                        }
                      />
                    ) : (
                      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                        {Object.entries(health.coverage).map(([name, cov]) => (
                          <CoverageCard
                            key={name}
                            name={name}
                            cov={cov}
                            runtimeNote={name === "loops" ? loopRuntimeNote(health) : undefined}
                          />
                        ))}
                      </div>
                    )}
                  </div>
                </SettingsCard>

                <SettingsCard
                  title="Manifest status"
                  description="The Gateway's summary of the manifest read it performed."
                >
                  <SettingsRow label="Manifest">
                    {health.manifest_found === true ? (
                      <Badge tone="green">manifest present</Badge>
                    ) : health.manifest_found === false ? (
                      <Badge tone="amber">manifest missing</Badge>
                    ) : (
                      <Badge tone="gray">manifest not reported</Badge>
                    )}
                  </SettingsRow>
                  <SettingsRow label="Unwired entries">
                    <UnwiredBadge
                      manifestFound={health.manifest_found}
                      count={health.unwired.length}
                    />
                  </SettingsRow>
                  {health.plugins !== null && (
                    <SettingsRow label="Plugin lifecycle">
                      <span className="text-xs text-muted-foreground">
                        {health.plugins.length === 0
                          ? "no plugins reported"
                          : `${health.plugins.length} plugin${health.plugins.length === 1 ? "" : "s"} reported by this endpoint; state and failures are listed under Plugins`}
                      </span>
                    </SettingsRow>
                  )}
                  {health.unwired.length > 0 && (
                    <div className="py-3">
                      <div className="rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 p-2 text-xs">
                        <strong className="font-semibold">Unwired:</strong>{" "}
                        {health.unwired.slice(0, 10).join(", ")}
                        {health.unwired.length > 10 && ` … +${health.unwired.length - 10} more`}
                      </div>
                    </div>
                  )}
                  <SettingsRow label="Capabilities">
                    <span className="text-xs text-muted-foreground">
                      {capabilitySummary(health)}
                    </span>
                  </SettingsRow>
                  {health.generated_at && (
                    <SettingsRow label="Generated">
                      <span className="text-xs text-muted-foreground">{health.generated_at}</span>
                    </SettingsRow>
                  )}
                </SettingsCard>
              </>
            ),
            4,
          )}
        </SectionTabPanel>

        {/* ── Autonomy & event bus ──────────────────────────────────────── */}
        <SectionTabPanel
          label={integrationTabLabel("runtime")}
          active={tab === "runtime"}
          className="space-y-4"
        >
          {healthBoundary(
            health !== null && (
              <SettingsCard
                title="Autonomy supervisor & event bus"
                description="Measured runtime state from GET /api/ops/integration-health. Manifest coverage is what the manifest declares; this is what the process is actually doing."
              >
                <div className="py-3">
                  <AutonomyPanel health={health} />
                </div>
              </SettingsCard>
            ),
            6,
          )}
        </SectionTabPanel>

        {/* ── Opt-in capabilities ───────────────────────────────────────── */}
        <SectionTabPanel
          label={integrationTabLabel("capabilities")}
          active={tab === "capabilities"}
          className="space-y-4"
        >
          {healthBoundary(
            health !== null && (
              <SettingsCard
                title="Opt-in capabilities"
                description="Every capability the Gateway reports, on or off, with the module and target that backs it."
                footer={
                  <span className="text-xs text-muted-foreground">
                    Enable a capability under <code>capabilities:</code> in <code>config.yaml</code>
                    , then restart the gateway.
                  </span>
                }
              >
                <SettingsRow
                  label="Filter by kind"
                  description="All capabilities, or only one kind."
                >
                  <div className="flex gap-1 flex-wrap">
                    <button
                      type="button"
                      onClick={() => setKindFilter("all")}
                      aria-pressed={kindFilter === "all"}
                      className={kindFilterButtonClass(kindFilter === "all")}
                    >
                      all
                    </button>
                    {kinds.map((k) => (
                      <button
                        key={k}
                        type="button"
                        onClick={() => setKindFilter(k)}
                        aria-pressed={kindFilter === k}
                        className={kindFilterButtonClass(kindFilter === k, "capitalize ")}
                      >
                        {k}
                      </button>
                    ))}
                  </div>
                </SettingsRow>

                <div className="py-3 space-y-1.5">
                  {shown.length === 0 && (
                    <EmptyState
                      title="No capabilities in this group"
                      hint={
                        caps.length === 0
                          ? capabilitiesReported
                            ? "The Gateway answered with an empty capability catalog."
                            : "The Gateway did not report a capability catalog."
                          : "The catalog was read; none of its capabilities is of this kind. Choose another filter."
                      }
                    />
                  )}
                  {shown.map((c) => (
                    <div
                      key={c.id}
                      className="rounded-xl border border-border bg-card p-2.5 flex items-start gap-2.5"
                    >
                      <span
                        className={`mt-0.5 size-2.5 rounded-full shrink-0 ${
                          !c.enabled
                            ? "bg-muted-foreground/40"
                            : c.loadable
                              ? "bg-agent-status-online"
                              : "bg-destructive"
                        }`}
                        title={
                          !c.enabled
                            ? "disabled"
                            : c.loadable
                              ? "enabled and loadable"
                              : "enabled but failed to load"
                        }
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5 flex-wrap">
                          <span className="text-xs font-semibold">{c.id}</span>
                          <Badge tone={c.enabled ? "green" : "gray"}>
                            {c.enabled ? "on" : "off"}
                          </Badge>
                          <span className="text-xs px-1.5 py-0.5 rounded-full bg-muted text-muted-foreground capitalize">
                            {c.kind}
                          </span>
                        </div>
                        <div className="text-xs text-muted-foreground">{c.description}</div>
                        <code className="text-xs text-muted-foreground break-all">
                          {c.module}:{c.target}
                        </code>
                        {c.error && (
                          <div className="text-xs text-destructive break-all">{c.error}</div>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              </SettingsCard>
            ),
            4,
          )}
        </SectionTabPanel>

        {/* ── Plugins ───────────────────────────────────────────────────── */}
        <SectionTabPanel
          label={integrationTabLabel("plugins")}
          active={tab === "plugins"}
          className="space-y-4"
        >
          <PluginInventoryPanel />
        </SectionTabPanel>
      </div>
    </div>
  );
}
