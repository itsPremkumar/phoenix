"use client";

import {
  Activity,
  Database,
  Gauge,
  Globe,
  Monitor,
  RefreshCw,
  Server,
  TriangleAlert,
  Wifi,
} from "lucide-react";
import type React from "react";
import { useCallback, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import {
  DataTablePage,
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import {
  Badge,
  Btn,
  DetailRow,
  LoadingRows,
  MeasuredNumber,
  NullDisclosure,
} from "@/components/ui";
import { formatScaledBytes } from "@/lib/byte-size";
import { errMsg } from "@/lib/http";
import {
  type Connectivity,
  connectivityView,
  fetchConnectivity,
  recheckConnectivity,
} from "@/lib/network";
import { type Probe, probeAll } from "@/lib/system";
import {
  fetchNetworkInterfaces,
  fetchSystemHistory,
  fetchSystemProcesses,
  fetchSystemVitals,
  type SystemHistoryPoint,
  type SystemNetworkInterfacesResponse,
  type SystemProcessesResponse,
  type SystemVitals,
} from "@/lib/systemMonitor";
import { formatGiB, formatUptime, loadToneClass } from "@/lib/vitals-format";
import { type ConsoleStats, fetchConsoleStats, fetchOpsVersion } from "@/lib/workspace";
import { SectionTabPanel } from "./SectionTabPanel";

/* -------------------------------------------------------------------------- *
 * Formatting helpers. Each one states its own absence in words, because the
 * defect this page exists to prevent is a bare dash that reads as a value.
 * -------------------------------------------------------------------------- */

function formatMB(mb: number | null): string {
  if (mb === null || !Number.isFinite(mb) || mb < 0) return "—";
  return `${Math.round(mb).toLocaleString()} MB`;
}

function formatBytes(n: number | null): string {
  if (n === null || !Number.isFinite(n) || n < 0) return "—";
  if (n === 0) return "0 B";
  return formatScaledBytes(n, ["B", "KiB", "MiB", "GiB", "TiB", "PiB"]);
}

function formatMbps(n: number): string {
  if (!Number.isFinite(n) || n < 0) return "—";
  return `${n.toFixed(1)} Mbps`;
}

function formatAge(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) return "not reported";
  if (seconds < 60) return `${Math.round(seconds)}s ago`;
  if (seconds < 3600) return `${Math.round(seconds / 60)}m ago`;
  return `${(seconds / 3600).toFixed(1)}h ago`;
}

function pct(value: number | null): string {
  if (value === null || !Number.isFinite(value)) return "not reported";
  return `${value.toFixed(1)}%`;
}

function num(value: number | null): string {
  if (value === null || !Number.isFinite(value)) return "not reported";
  return value.toLocaleString();
}

/** Tone from a load percentage. Never green for an unreported value. */
function loadTone(percent: number | null): "green" | "amber" | "red" | "gray" {
  if (percent === null) return "gray";
  if (percent >= 90) return "red";
  if (percent >= 70) return "amber";
  return "green";
}

/** A labelled load bar. `null` renders as an unmeasured bar, never as 0%. */
function LoadBar({ percent, label }: { percent: number | null; label: string }) {
  return (
    <div className="flex items-center gap-2">
      <div className="h-2 w-full min-w-16 rounded-full bg-muted overflow-hidden" aria-hidden="true">
        <div
          className={`h-full rounded-full ${loadToneClass(loadTone(percent))}`}
          style={{ width: percent === null ? "0%" : `${Math.min(100, Math.max(0, percent))}%` }}
        />
      </div>
      <progress
        className="sr-only"
        value={percent === null ? undefined : Math.round(percent)}
        max={100}
        aria-label={label}
        aria-valuetext={
          percent === null ? `${label}: not reported` : `${label}: ${percent.toFixed(1)}%`
        }
      />
      <span className="w-14 shrink-0 text-right text-xs font-medium tabular-nums">
        {percent === null ? "not reported" : `${percent.toFixed(1)}%`}
      </span>
    </div>
  );
}

/**
 * A one-metric tile.
 *
 * The glyph says which thing this is and the noun is always present, so a
 * number is never left to speak for itself.
 */
function Tile({
  icon,
  value,
  label,
  title,
  tone = "gray",
}: {
  icon: React.ReactNode;
  value: string;
  label: string;
  title: string;
  tone?: "green" | "amber" | "red" | "gray";
}) {
  return (
    <div
      title={title}
      className="rounded-xl border border-border/60 bg-card/60 px-3 py-2.5"
      data-tile={label}
    >
      <div className="flex items-center gap-1.5 text-muted-foreground">
        <span
          className={
            tone === "red"
              ? "text-agent-status-error"
              : tone === "amber"
                ? "text-agent-status-attention"
                : tone === "green"
                  ? "text-agent-status-online"
                  : ""
          }
          aria-hidden="true"
        >
          {icon}
        </span>
        <span className="text-xs font-medium uppercase tracking-wide">{label}</span>
      </div>
      <div className="mt-1 text-sm font-bold leading-tight break-words">{value}</div>
    </div>
  );
}

/**
 * A measured time series as a sparkline.
 *
 * The window is stated in the caption, and a series with no samples says so
 * rather than drawing an empty box that reads as a flat line at zero.
 */
function Sparkline({
  points,
  pick,
  label,
  unit,
  tone,
}: {
  points: SystemHistoryPoint[];
  pick: (p: SystemHistoryPoint) => number | null;
  label: string;
  unit: string;
  /** A semantic token class, e.g. `text-agent-accent-8`; the stroke is currentColor. */
  tone: string;
}) {
  const values = points.map(pick);
  const finite = values.filter((v): v is number => v !== null && Number.isFinite(v));

  if (finite.length < 2) {
    return (
      <div className="space-y-1">
        <div className="text-xs font-semibold">{label}</div>
        <p className="text-xs text-muted-foreground">
          Not enough measured samples to draw a trend, so no line is drawn rather than a fabricated
          one.
        </p>
      </div>
    );
  }

  const width = 100;
  const height = 28;
  const max = Math.max(...finite);
  const min = Math.min(...finite);
  const span = max - min || 1;
  const step = width / (finite.length - 1);

  const path = finite
    .map((v, i) => {
      const x = i * step;
      const y = height - ((v - min) / span) * (height - 3) - 1.5;
      return `${i === 0 ? "M" : "L"}${x.toFixed(2)},${y.toFixed(2)}`;
    })
    .join(" ");

  return (
    <div className="space-y-1">
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-xs font-semibold">{label}</span>
        <span className="text-xs text-muted-foreground tabular-nums">
          {min.toFixed(1)}–{max.toFixed(1)} {unit}
        </span>
      </div>
      <svg
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        className="h-7 w-full"
        role="img"
        aria-label={`${label}: ${finite.length} measured samples, ranging ${min.toFixed(1)} to ${max.toFixed(1)} ${unit}`}
      >
        <path
          d={path}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          vectorEffect="non-scaling-stroke"
          className={tone}
        />
      </svg>
    </div>
  );
}

/* -------------------------------------------------------------------------- *
 * Reading shape. Every field is optional because every read can fail alone,
 * and a failed read is stated as such rather than defaulted to a zero.
 * -------------------------------------------------------------------------- */

interface VitalsData {
  version: string;
  stats: ConsoleStats | null;
  statsError: string | null;
  host: SystemVitals | null;
  hostError: string | null;
  connectivity: Connectivity | null;
  connectivityError: string | null;
  probes: Probe[];
  probesFailed: boolean;
  history: SystemHistoryPoint[];
  historyError: string | null;
  processes: SystemProcessesResponse | null;
  processesError: string | null;
  interfaces: SystemNetworkInterfacesResponse | null;
  interfacesError: string | null;
}

/**
 * The full monitor behind the header's vitals strip.
 *
 * The strip answers "is the backend there"; this page answers everything else
 * an operator asks once that is settled — how fast is the link, per endpoint;
 * how loaded is the box; which subsystems are answering; what has this
 * workspace done. Each read is independent and names itself when it fails, so
 * a Gateway that answers the host monitor but not the processes route shows
 * the host and states the gap, rather than blanking the page.
 */
export function VitalsSection() {
  const [data, setData] = useState<VitalsData | null>(null);
  const [loading, setLoading] = useState(true);
  const [rechecking, setRechecking] = useState(false);
  const [recheckError, setRecheckError] = useState<string | null>(null);

  const load = useCallback(async () => {
    const [statsRes, hostRes, connRes, probesRes, historyRes, procRes, ifaceRes] =
      await Promise.allSettled([
        fetchConsoleStats(),
        fetchSystemVitals(),
        fetchConnectivity(),
        probeAll(),
        fetchSystemHistory(5),
        fetchSystemProcesses(12, "memory"),
        fetchNetworkInterfaces(),
      ]);

    const hostError = hostRes.status === "rejected" ? errMsg(hostRes.reason) : null;
    const connError = connRes.status === "rejected" ? errMsg(connRes.reason) : null;
    const statsError = statsRes.status === "rejected" ? errMsg(statsRes.reason) : null;
    const probesFailed = probesRes.status === "rejected";
    const historyError = historyRes.status === "rejected" ? errMsg(historyRes.reason) : null;
    const processesError = procRes.status === "rejected" ? errMsg(procRes.reason) : null;
    const interfacesError = ifaceRes.status === "rejected" ? errMsg(ifaceRes.reason) : null;

    let version = "unknown";
    try {
      version = await fetchOpsVersion();
    } catch {
      version = "unknown";
    }

    const procValue = procRes.status === "fulfilled" ? procRes.value : null;
    const ifaceValue = ifaceRes.status === "fulfilled" ? ifaceRes.value : null;

    setData({
      version,
      stats: statsRes.status === "fulfilled" ? statsRes.value : null,
      statsError,
      host: hostRes.status === "fulfilled" ? hostRes.value : null,
      hostError,
      connectivity: connRes.status === "fulfilled" ? connRes.value : null,
      connectivityError: connError,
      probes: probesRes.status === "fulfilled" ? probesRes.value : [],
      probesFailed,
      history: historyRes.status === "fulfilled" ? historyRes.value.points : [],
      historyError,
      processes: procValue,
      processesError,
      interfaces: ifaceValue,
      interfacesError,
    });
    setLoading(false);
  }, []);

  useInitialLoad(load);

  const onRecheck = useCallback(async () => {
    if (rechecking) return;
    setRechecking(true);
    setRecheckError(null);
    try {
      // The recheck's response is deliberately not painted: the page re-reads
      // the whole connectivity record so nothing is shown that the server has
      // not just confirmed.
      await recheckConnectivity();
      await load();
    } catch (e) {
      setRecheckError(errMsg(e));
      await load();
    } finally {
      setRechecking(false);
    }
  }, [rechecking, load]);

  if (loading || !data) {
    return (
      <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
        <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
          <PageHeader
            title="Vitals"
            description="Reading every live measurement from this Gateway…"
          />
          <LoadingRows what="the system, network and subsystem readings" rows={4} />
        </div>
      </div>
    );
  }

  return (
    <VitalsBody
      data={data}
      onRecheck={() => void onRecheck()}
      rechecking={rechecking}
      recheckError={recheckError}
      onRefresh={() => void load()}
    />
  );
}

/* -------------------------------------------------------------------------- *
 * Navigation: one tab per question the page answers. Every panel stays
 * mounted and is only hidden when inactive, so a scroll position and a
 * in-flight re-check survive a switch. `PageTabs` emits no DOM ids, so each
 * panel is named by its tab label.
 * -------------------------------------------------------------------------- */

const VITALS_TABS = [
  { id: "host", label: "Host" },
  { id: "load", label: "Load" },
  { id: "network", label: "Network" },
  { id: "processes", label: "Processes" },
  { id: "subsystems", label: "Subsystems" },
  { id: "workspace", label: "Workspace" },
] as const;

type VitalsTab = (typeof VITALS_TABS)[number]["id"];

function tabLabel(id: VitalsTab): string {
  return VITALS_TABS.find((tab) => tab.id === id)?.label ?? id;
}

/** Narrow a `PageTabs` selection back to this page's own tab union. */
function isVitalsTab(value: string): value is VitalsTab {
  return VITALS_TABS.some((tab) => tab.id === value);
}

/* -------------------------------------------------------------------------- *
 * Read states. A failed read names the read and repeats the Gateway's reason;
 * a read that has not answered is not emptiness, and neither is a zero.
 * -------------------------------------------------------------------------- */

/** The sentence a failed read states: the read's name plus the server's reason. */
function readFailure(what: string, reason: string | null): string {
  const detail = reason?.trim()
    ? reason
    : "The Gateway gave no reason, so nothing here is measured — not even emptiness.";
  return `Could not read ${what}. ${detail}`;
}

/**
 * One independent read in the shared four-state boundary.
 *
 * `what` names the read the way a route does, so the error sentence stays
 * actionable when several reads on one page fail differently.
 */
function ReadBoundary({
  what,
  error,
  loading = false,
  empty = false,
  emptyState,
  skeleton,
  onRetry,
  children = null,
}: {
  what: string;
  error: string | null;
  loading?: boolean;
  empty?: boolean;
  emptyState?: React.ReactNode;
  skeleton?: React.ReactNode;
  onRetry: () => void;
  children?: React.ReactNode;
}) {
  return (
    <StateBoundary
      loading={loading}
      error={error ? readFailure(what, error) : null}
      empty={empty}
      emptyState={emptyState}
      skeleton={skeleton}
      onRetry={onRetry}
    >
      {children}
    </StateBoundary>
  );
}

/** The render half, split out so the data half stays readable. */
function VitalsBody({
  data,
  onRecheck,
  rechecking,
  recheckError,
  onRefresh,
}: {
  data: VitalsData;
  onRecheck: () => void;
  rechecking: boolean;
  recheckError: string | null;
  onRefresh: () => void;
}) {
  const [tab, setTab] = useState<VitalsTab>("host");
  const link = connectivityView(data.connectivity ?? null, data.connectivityError !== null);
  const host = data.host;
  const stats = data.stats;
  const connectivity = data.connectivity;
  const processes = data.processes;
  const interfaces = data.interfaces;

  const selectTab = (id: string) => {
    if (isVitalsTab(id)) setTab(id);
  };

  // A count is only claimed when its read succeeded: an unreachable route must
  // not render as a measured zero.
  const tabItems = [
    { id: "host", label: tabLabel("host") },
    { id: "load", label: tabLabel("load") },
    {
      id: "network",
      label: tabLabel("network"),
      count: connectivity ? connectivity.targets.length : null,
    },
    {
      id: "processes",
      label: tabLabel("processes"),
      count: processes?.processes ? processes.processes.length : null,
    },
    {
      id: "subsystems",
      label: tabLabel("subsystems"),
      count: data.probesFailed ? null : data.probes.length,
    },
    { id: "workspace", label: tabLabel("workspace") },
  ];

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Vitals"
          description="Every live measurement this Gateway reports: the internet link per endpoint, how loaded the machine is, which subsystems are answering, and what this workspace has done."
          badge={
            <Badge tone={data.connectivityError ? "gray" : link.tone}>
              <Globe className="size-3" />
              {link.value} {link.label}
            </Badge>
          }
          actions={
            <Btn
              variant="ghost"
              onClick={onRefresh}
              ariaLabel="Refresh: re-read every measurement on this page"
            >
              <RefreshCw className="size-3.5" />
              Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Vitals domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
            />
          }
        />

        <div className="flex items-center gap-1.5 flex-wrap">
          <MeasuredNumber
            value={host && host.ram.percent !== null ? Math.round(host.ram.percent) : null}
            noun="% RAM"
          />
          <MeasuredNumber value={host ? Math.round(host.cpu.percent) : null} noun="% CPU" />
          {connectivity ? (
            <MeasuredNumber
              value={connectivity.latency_ms === null ? null : Math.round(connectivity.latency_ms)}
              noun="ms link"
            />
          ) : (
            <Badge tone="amber" title="GET /api/ops/network did not answer.">
              link not reported
            </Badge>
          )}
          <MeasuredNumber value={stats ? stats.runs : null} noun="runs" />
        </div>

        {/* ── Host: identity, then the conditions the monitor raised ───────── */}
        <SectionTabPanel
          label={tabLabel("host")}
          active={tab === "host"}
          className="space-y-4 focus-visible:outline-none"
        >
          <SettingsCard
            title="Host"
            description="The machine this Gateway runs on, from GET /api/system/vitals (system)."
          >
            <div className="py-3">
              <ReadBoundary
                what="host information"
                error={data.hostError}
                empty={!host}
                emptyState={
                  <NullDisclosure
                    what="host information"
                    why="the host monitor has not answered for this view"
                  />
                }
                onRetry={onRefresh}
              >
                {host ? (
                  <div className="grid gap-x-6 gap-y-1 sm:grid-cols-2">
                    <DetailRow label="Hostname" value={host.system.hostname || "not reported"} />
                    <DetailRow
                      label="Operating system"
                      value={
                        [host.system.os, host.system.os_version].filter(Boolean).join(" ") ||
                        "not reported"
                      }
                    />
                    <DetailRow label="Uptime" value={formatUptime(host.system.uptime_seconds)} />
                    <DetailRow label="Health" value={host.health || "not reported"} />
                    <DetailRow
                      label="Detailed telemetry"
                      // The wire field is still `psutil_available`, but the server now
                      // reads the OS counters directly (sysinfo), so claiming "psutil"
                      // here would name a source that is not involved.
                      value={
                        host.psutil_available
                          ? "available (host OS counters)"
                          : "not available on this host"
                      }
                    />
                    <DetailRow label="Phoenix version" value={`v${data.version}`} />
                  </div>
                ) : null}
              </ReadBoundary>
            </div>
          </SettingsCard>

          <SettingsCard
            title="Active alerts"
            description="Conditions the host monitor has raised, from GET /api/system/vitals (alerts)."
          >
            <div className="py-3">
              <ReadBoundary
                what="host alerts"
                error={data.hostError}
                empty={!host || host.alerts.length === 0}
                emptyState={
                  host ? (
                    <p className="text-xs text-muted-foreground">
                      No active alerts. The Gateway measured and raised none.
                    </p>
                  ) : (
                    <NullDisclosure
                      what="host alerts"
                      why="the host monitor has not answered for this view"
                    />
                  )
                }
                onRetry={onRefresh}
              >
                {host && host.alerts.length > 0 ? (
                  <ul className="space-y-1.5">
                    {host.alerts.map((a) => (
                      <li
                        key={a.key}
                        className="flex items-start gap-2 rounded-lg border border-border/50 bg-card/40 px-2.5 py-1.5 text-xs"
                      >
                        <TriangleAlert
                          className={`mt-0.5 size-3.5 shrink-0 ${a.severity === "critical" ? "text-agent-status-error" : "text-agent-status-attention"}`}
                          aria-hidden="true"
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex items-baseline gap-2 flex-wrap">
                            <span className="font-semibold">{a.category}</span>
                            <Badge tone={a.severity === "critical" ? "red" : "amber"}>
                              {a.severity || "unknown severity"}
                            </Badge>
                          </div>
                          <p className="text-muted-foreground">{a.message}</p>
                          {a.value !== null && a.threshold !== null && (
                            <p className="mt-0.5 font-mono text-xs text-muted-foreground">
                              measured {a.value} against a threshold of {a.threshold}
                            </p>
                          )}
                        </div>
                      </li>
                    ))}
                  </ul>
                ) : null}
              </ReadBoundary>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Load: the host's four resource domains ───────────────────────── */}
        <SectionTabPanel
          label={tabLabel("load")}
          active={tab === "load"}
          className="space-y-4 focus-visible:outline-none"
        >
          <SettingsCard
            title="Memory"
            description="Host RAM and swap, from GET /api/system/vitals (memory)."
          >
            <div className="py-3">
              <ReadBoundary
                what="host memory readings"
                error={data.hostError}
                empty={!host}
                emptyState={
                  <NullDisclosure
                    what="host memory readings"
                    why="the host monitor has not answered for this view"
                  />
                }
                onRetry={onRefresh}
              >
                {host ? (
                  <div className="space-y-3">
                    <LoadBar percent={host.ram.percent} label="RAM used" />
                    <div className="grid gap-x-6 gap-y-1 sm:grid-cols-2">
                      <DetailRow label="Used" value={formatGiB(host.ram.used_mb)} />
                      <DetailRow label="Total installed" value={formatGiB(host.ram.total_mb)} />
                      <DetailRow label="Available" value={formatGiB(host.ram.available_mb)} />
                      <DetailRow label="Free" value={formatGiB(host.ram.free_mb)} />
                      <DetailRow label="Used percentage" value={pct(host.ram.percent)} />
                      <DetailRow label="Used, in MB" value={formatMB(host.ram.used_mb)} />
                    </div>
                    <p className="text-xs text-muted-foreground">
                      Swap: {formatGiB(host.swap.used_mb)} used of {formatGiB(host.swap.total_mb)} (
                      {pct(host.swap.percent)}), {formatGiB(host.swap.free_mb)} free.
                    </p>
                    <Sparkline
                      points={data.history}
                      pick={(p) => p.ram_percent}
                      label="RAM load, last 5 minutes"
                      unit="%"
                      tone="text-agent-accent-3"
                    />
                  </div>
                ) : null}
              </ReadBoundary>
            </div>
          </SettingsCard>

          <SettingsCard
            title="Processor"
            description="Host CPU, from GET /api/system/vitals (cpu)."
          >
            <div className="py-3">
              <ReadBoundary
                what="host CPU readings"
                error={data.hostError}
                empty={!host}
                emptyState={
                  <NullDisclosure
                    what="host CPU readings"
                    why="the host monitor has not answered for this view"
                  />
                }
                onRetry={onRefresh}
              >
                {host ? (
                  <div className="space-y-3">
                    <LoadBar percent={host.cpu.percent} label="CPU used" />
                    <div className="grid gap-x-6 gap-y-1 sm:grid-cols-2">
                      <DetailRow
                        label="Cores"
                        value={host.cpu.cores ? num(host.cpu.cores) : "not reported"}
                      />
                      <DetailRow
                        label="Physical cores"
                        value={
                          host.cpu.physical_cores === null
                            ? "not reported"
                            : num(host.cpu.physical_cores)
                        }
                      />
                      <DetailRow
                        label="Current frequency"
                        value={
                          host.cpu.frequency_mhz === null
                            ? "not reported"
                            : `${Math.round(host.cpu.frequency_mhz)} MHz`
                        }
                      />
                      <DetailRow
                        label="Maximum frequency"
                        value={
                          host.cpu.max_frequency_mhz === null
                            ? "not reported"
                            : `${Math.round(host.cpu.max_frequency_mhz)} MHz`
                        }
                      />
                    </div>
                    <Sparkline
                      points={data.history}
                      pick={(p) => p.cpu_percent}
                      label="CPU load, last 5 minutes"
                      unit="%"
                      tone="text-agent-accent-7"
                    />
                  </div>
                ) : null}
              </ReadBoundary>
            </div>
          </SettingsCard>

          <SettingsCard
            title="Storage"
            description="Per-mount disk usage, from GET /api/system/vitals (disks)."
          >
            <div className="py-3">
              <DataTablePage
                caption="Disk mounts"
                rows={host?.disks ?? []}
                rowKey={(d) => `${d.mount}:${d.device}`}
                error={data.hostError ? readFailure("host disk readings", data.hostError) : null}
                columns={[
                  {
                    id: "mount",
                    header: "Mount",
                    cell: (d) => <span className="font-mono">{d.mount}</span>,
                  },
                  {
                    id: "device",
                    header: "Device",
                    cell: (d) => (
                      <span className="font-mono text-agent-ink-secondary">{d.device || "—"}</span>
                    ),
                  },
                  {
                    id: "filesystem",
                    header: "Filesystem",
                    cell: (d) => (
                      <span className="text-agent-ink-secondary">{d.filesystem || "—"}</span>
                    ),
                  },
                  {
                    id: "used",
                    header: "Used",
                    cell: (d) => <span className="tabular-nums">{formatGiB(d.used_mb)}</span>,
                  },
                  {
                    id: "total",
                    header: "Total",
                    cell: (d) => <span className="tabular-nums">{formatGiB(d.total_mb)}</span>,
                  },
                  {
                    id: "free",
                    header: "Free",
                    cell: (d) => <span className="tabular-nums">{formatGiB(d.free_mb)}</span>,
                  },
                  {
                    id: "load",
                    header: "Load",
                    cell: (d) => <LoadBar percent={d.percent} label={`${d.mount} used`} />,
                  },
                ]}
                empty={
                  host ? (
                    <NullDisclosure
                      what="disk mounts"
                      why="the Gateway reported no mounts for this host"
                    />
                  ) : (
                    <NullDisclosure
                      what="host disk readings"
                      why="the host monitor has not answered for this view"
                    />
                  )
                }
              />
            </div>
          </SettingsCard>

          {host && host.gpus.length > 0 && (
            <SettingsCard
              title="Graphics"
              description="Per-GPU utilisation, memory and temperature, from GET /api/system/vitals (gpus)."
            >
              <div className="grid gap-2 py-3 sm:grid-cols-2">
                {host.gpus.map((g) => (
                  <div
                    key={g.index}
                    className="rounded-xl border border-border/60 bg-card/60 p-3 space-y-2"
                  >
                    <div className="flex items-baseline justify-between gap-2">
                      <span className="text-xs font-semibold">{g.name}</span>
                      <span className="text-xs text-muted-foreground">
                        {g.vendor || "vendor not reported"}
                      </span>
                    </div>
                    <LoadBar percent={g.utilization_percent} label={`${g.name} utilisation`} />
                    <div className="grid gap-x-4 gap-y-1 sm:grid-cols-2">
                      <DetailRow
                        label="Memory"
                        value={
                          g.memory_total_mb === null
                            ? "not reported"
                            : `${formatGiB(g.memory_used_mb)} of ${formatGiB(g.memory_total_mb)}`
                        }
                      />
                      <DetailRow label="Memory load" value={pct(g.memory_percent)} />
                      <DetailRow
                        label="Temperature"
                        value={
                          g.temperature_c === null
                            ? "not reported"
                            : `${g.temperature_c.toFixed(0)} °C`
                        }
                      />
                      <DetailRow label="Reported by" value={g.source || "not reported"} />
                    </div>
                  </div>
                ))}
              </div>
            </SettingsCard>
          )}
        </SectionTabPanel>

        {/* ── Network: link, throughput and interfaces ─────────────────────── */}
        <SectionTabPanel
          label={tabLabel("network")}
          active={tab === "network"}
          className="space-y-4 focus-visible:outline-none"
        >
          <SettingsCard
            title="Internet link"
            description="The runtime's own four-state connectivity reading with per-endpoint round-trips, from GET /api/ops/network — not the host monitor's single TCP probe."
          >
            <div className="py-3">
              <ReadBoundary
                what="the internet connectivity reading"
                error={data.connectivityError}
                empty={!connectivity}
                emptyState={
                  <NullDisclosure
                    what="connectivity reading"
                    why="the route has not answered for this view yet"
                  />
                }
                onRetry={onRefresh}
              >
                {connectivity ? (
                  <div className="space-y-3">
                    <div className="flex items-center gap-2 flex-wrap">
                      <Badge tone={link.tone}>{link.value}</Badge>
                      <span className="text-xs text-muted-foreground">{link.title}</span>
                      {link.canRetry && (
                        <Btn
                          variant="ghost"
                          onClick={onRecheck}
                          disabled={rechecking}
                          className="!px-2 !py-1 !text-xs"
                        >
                          <RefreshCw className={`size-3 ${rechecking ? "animate-spin" : ""}`} />
                          {rechecking ? "Re-checking…" : "Measure now"}
                        </Btn>
                      )}
                    </div>
                    {recheckError && (
                      <p className="text-xs text-agent-status-attention">
                        Last re-check did not run: {recheckError}
                      </p>
                    )}

                    <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                      <Tile
                        icon={<Wifi className="size-3.5" />}
                        value={
                          connectivity.latency_ms === null
                            ? "not reported"
                            : `${Math.round(connectivity.latency_ms)} ms`
                        }
                        label="mean round-trip"
                        tone={link.tone}
                        title={
                          connectivity.latency_ms === null
                            ? "Mean connect round-trip: NOT REPORTED. No reachable endpoint produced a latency in the last probe, so this is not 0 ms."
                            : `Mean measured TCP connect round-trip across the reachable endpoints. It is a TCP connect only — no HTTP request and no payload — so it measures the route, not any provider's health. From GET /api/ops/network (latency_ms).`
                        }
                      />
                      <Tile
                        icon={<Activity className="size-3.5" />}
                        value={formatAge(connectivity.observed_age_seconds)}
                        label="reading age"
                        title="Seconds since the last completed probe. The route carries no wall-clock timestamp because the reading is stamped from a monotonic clock, so an age is the only honest figure."
                      />
                      <Tile
                        icon={<Server className="size-3.5" />}
                        value={connectivity.monitoring ? "measuring" : "not measuring"}
                        label="monitor state"
                        title={`Whether this Gateway process is measuring connectivity at all. ${connectivity.reason ? `Reason: ${connectivity.reason}.` : ""}`}
                      />
                    </div>

                    {connectivity.targets.length > 0 && (
                      <DataTablePage
                        caption="Per endpoint"
                        rows={connectivity.targets}
                        rowKey={(t) => t.name}
                        columns={[
                          {
                            id: "endpoint",
                            header: "Endpoint",
                            cell: (t) => <span className="font-mono">{t.name}</span>,
                          },
                          {
                            id: "reachable",
                            header: "Reachable",
                            cell: (t) => (
                              <Badge tone={t.reachable ? "green" : "red"}>
                                {t.reachable ? "yes" : "no"}
                              </Badge>
                            ),
                          },
                          {
                            id: "round-trip",
                            header: "Round-trip",
                            cell: (t) => (
                              <span className="font-mono tabular-nums">
                                {t.latency_ms === null
                                  ? "not reported"
                                  : `${t.latency_ms.toFixed(1)} ms`}
                              </span>
                            ),
                          },
                          { id: "failure", header: "Failure", cell: (t) => t.failure_kind || "—" },
                          {
                            id: "detail",
                            header: "Detail",
                            cell: (t) => (
                              <span className="text-agent-ink-secondary">{t.detail || "—"}</span>
                            ),
                          },
                        ]}
                        empty={
                          <span className="text-agent-ink-secondary">
                            No endpoints were reported, so no per-endpoint round-trip was measured.
                          </span>
                        }
                      />
                    )}
                  </div>
                ) : null}
              </ReadBoundary>
            </div>
          </SettingsCard>

          {connectivity && (
            <SettingsCard
              title="Probe schedule"
              description="The automatic re-probe timetable as the backend itself decided it, from GET /api/ops/network (retry)."
            >
              <SettingsRow label="Automatic re-probing">
                <span className="text-xs font-medium">
                  {connectivity.retry.automatic
                    ? connectivity.retry.retrying
                      ? "running — retrying until the link returns"
                      : "running"
                    : "switched off in this process"}
                </span>
              </SettingsRow>
              <SettingsRow label="Next probe in">
                <span className="text-xs font-medium tabular-nums">
                  {connectivity.retry.next_probe_seconds === null
                    ? "not reported"
                    : `~${Math.round(connectivity.retry.next_probe_seconds)}s`}
                </span>
              </SettingsRow>
              <SettingsRow label="Poll interval">
                <span className="text-xs font-medium tabular-nums">
                  {connectivity.retry.poll_interval_seconds === null
                    ? "not reported"
                    : `${connectivity.retry.poll_interval_seconds}s`}
                </span>
              </SettingsRow>
              <SettingsRow label="Backoff ceiling">
                <span className="text-xs font-medium tabular-nums">
                  {connectivity.retry.backoff_max_seconds === null
                    ? "not reported"
                    : `${connectivity.retry.backoff_max_seconds}s`}
                </span>
              </SettingsRow>
              <SettingsRow label="Network attempt allowed">
                <span className="text-xs font-medium">
                  {connectivity.allows_network_attempt === null
                    ? "not reported"
                    : connectivity.allows_network_attempt
                      ? "yes"
                      : "no"}
                </span>
              </SettingsRow>
              <SettingsRow label="Parked-work durability">
                <span className="text-xs font-medium">
                  {connectivity.parked_durability || "not reported"}
                </span>
              </SettingsRow>
            </SettingsCard>
          )}

          <SettingsCard
            title="Throughput"
            description="Live send/receive rate and total bytes moved, from GET /api/system/vitals (network)."
          >
            <div className="py-3">
              <ReadBoundary
                what="host throughput readings"
                error={data.hostError}
                empty={!host}
                emptyState={
                  <NullDisclosure
                    what="host throughput readings"
                    why="the host monitor has not answered for this view"
                  />
                }
                onRetry={onRefresh}
              >
                {host ? (
                  <div className="space-y-3">
                    <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
                      <Tile
                        icon={<Activity className="size-3.5" />}
                        value={formatMbps(host.network.upload_mbps)}
                        label="upload"
                        title="Current upload rate measured on the host, from GET /api/system/vitals (network.upload_mbps)."
                      />
                      <Tile
                        icon={<Activity className="size-3.5" />}
                        value={formatMbps(host.network.download_mbps)}
                        label="download"
                        title="Current download rate measured on the host, from GET /api/system/vitals (network.download_mbps)."
                      />
                      <Tile
                        icon={<Database className="size-3.5" />}
                        value={formatBytes(host.network.bytes_sent)}
                        label="total sent"
                        title="Lifetime bytes sent on the host, from GET /api/system/vitals (network.bytes_sent)."
                      />
                      <Tile
                        icon={<Database className="size-3.5" />}
                        value={formatBytes(host.network.bytes_recv)}
                        label="total received"
                        title="Lifetime bytes received on the host, from GET /api/system/vitals (network.bytes_recv)."
                      />
                    </div>

                    <div className="grid gap-3 sm:grid-cols-2">
                      <Sparkline
                        points={data.history}
                        pick={(p) => p.download_mbps}
                        label="Download, last 5 minutes"
                        unit="Mbps"
                        tone="text-agent-accent-8"
                      />
                      <Sparkline
                        points={data.history}
                        pick={(p) => p.upload_mbps}
                        label="Upload, last 5 minutes"
                        unit="Mbps"
                        tone="text-agent-accent-2"
                      />
                    </div>
                    {data.historyError && (
                      <p className="text-xs text-muted-foreground">
                        Trend not drawn — the history read failed: {data.historyError}.
                      </p>
                    )}
                  </div>
                ) : null}
              </ReadBoundary>
            </div>
          </SettingsCard>

          <SettingsCard
            title="Network interfaces"
            description="Per-interface state and counters, from GET /api/system/network/interfaces."
          >
            <div className="py-3">
              {data.interfacesError ? (
                <ReadBoundary
                  what="network interface readings"
                  error={data.interfacesError}
                  onRetry={onRefresh}
                />
              ) : !interfaces ? (
                <NullDisclosure
                  what="interface list"
                  why="the route has not answered for this view yet"
                />
              ) : interfaces.interfaces === null ? (
                // A disclosed host limitation: null, never a fabricated empty list.
                <p className="text-xs text-muted-foreground">
                  Interface enumeration is not supported on this host
                  {interfaces.reason ? ` — ${interfaces.reason}` : ""}. No interface is claimed to
                  exist.
                </p>
              ) : (
                <DataTablePage
                  caption="Interfaces"
                  rows={interfaces.interfaces}
                  rowKey={(i) => i.name}
                  columns={[
                    {
                      id: "name",
                      header: "Interface",
                      cell: (i) => <span className="font-mono font-medium">{i.name}</span>,
                    },
                    {
                      id: "state",
                      header: "State",
                      cell: (i) => (
                        <Badge tone={i.is_up ? "green" : "gray"}>{i.is_up ? "up" : "down"}</Badge>
                      ),
                    },
                    {
                      id: "speed",
                      header: "Link speed",
                      cell: (i) => (
                        <span className="tabular-nums">
                          {i.speed_mbps === null ? "not reported" : `${i.speed_mbps} Mbps`}
                        </span>
                      ),
                    },
                    {
                      id: "ipv4",
                      header: "IPv4",
                      cell: (i) => (
                        <span className="font-mono text-agent-ink-secondary">
                          {i.ipv4.length ? i.ipv4.join(", ") : "none"}
                        </span>
                      ),
                    },
                    {
                      id: "sent",
                      header: "Sent",
                      cell: (i) => (
                        <span className="tabular-nums">{formatBytes(i.bytes_sent)}</span>
                      ),
                    },
                    {
                      id: "received",
                      header: "Received",
                      cell: (i) => (
                        <span className="tabular-nums">{formatBytes(i.bytes_recv)}</span>
                      ),
                    },
                  ]}
                  empty={<NullDisclosure what="interfaces" why="the Gateway reported none" />}
                />
              )}
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Processes: what is consuming the host right now ──────────────── */}
        <SectionTabPanel
          label={tabLabel("processes")}
          active={tab === "processes"}
          className="space-y-4 focus-visible:outline-none"
        >
          <SettingsCard
            title="Busiest processes"
            description="Top processes by memory, from GET /api/system/processes. Safe telemetry only — no command lines and no environment."
          >
            <div className="py-3">
              {data.processesError ? (
                <ReadBoundary
                  what="host process readings"
                  error={data.processesError}
                  onRetry={onRefresh}
                />
              ) : !processes ? (
                <NullDisclosure
                  what="process list"
                  why="the route has not answered for this view yet"
                />
              ) : processes.processes === null ? (
                // The route succeeded and told us it could not enumerate. That is a
                // THIRD state, distinct from "no processes" and from a failed read.
                <p className="text-xs text-muted-foreground">
                  Process telemetry is not available on this host
                  {processes.reason ? ` — ${processes.reason}` : ""}. An absent list here is not a
                  host running no processes.
                </p>
              ) : (
                <DataTablePage
                  caption="Top processes by memory"
                  rows={processes.processes}
                  rowKey={(p) => `${p.pid}-${p.name}`}
                  columns={[
                    {
                      id: "pid",
                      header: "PID",
                      cell: (p) => (
                        <span className="font-mono text-agent-ink-secondary">{p.pid}</span>
                      ),
                    },
                    {
                      id: "name",
                      header: "Name",
                      cell: (p) => <span className="font-medium">{p.name}</span>,
                    },
                    {
                      id: "memory",
                      header: "Memory",
                      cell: (p) => <span className="tabular-nums">{formatMB(p.memory_mb)}</span>,
                    },
                    {
                      id: "memory-percent",
                      header: "Memory %",
                      cell: (p) => <span className="tabular-nums">{pct(p.memory_percent)}</span>,
                    },
                    {
                      id: "cpu-percent",
                      header: "CPU %",
                      cell: (p) => <span className="tabular-nums">{pct(p.cpu_percent)}</span>,
                    },
                    {
                      id: "status",
                      header: "Status",
                      cell: (p) => (
                        <span className="text-agent-ink-secondary">{p.status || "—"}</span>
                      ),
                    },
                  ]}
                  empty={<NullDisclosure what="processes" why="the Gateway reported none" />}
                />
              )}
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Subsystems: every probe, three verdicts ──────────────────────── */}
        <SectionTabPanel
          label={tabLabel("subsystems")}
          active={tab === "subsystems"}
          className="space-y-4 focus-visible:outline-none"
        >
          <SettingsCard
            title="Subsystem readiness"
            description="Every subsystem the Gateway probes, from GET /api/features."
          >
            <div className="py-3">
              <ReadBoundary
                what="subsystem probes"
                error={
                  data.probesFailed
                    ? "The probe request itself failed, so no subsystem was measured. This is neither 0 of 7 nor 7 of 7 — nobody measured anything."
                    : null
                }
                empty={!data.probesFailed && data.probes.length === 0}
                emptyState={
                  <p className="text-xs text-muted-foreground">
                    The Gateway reported no subsystems to probe, which is its answer rather than a
                    failed measurement.
                  </p>
                }
                onRetry={onRefresh}
              >
                <ul className="space-y-1.5">
                  {data.probes.map((p) => (
                    <li key={p.key} className="flex items-start gap-2 text-xs">
                      <span
                        className={`mt-1 size-2 shrink-0 rounded-full ${p.ok === null ? "bg-muted-foreground" : p.ok ? "bg-agent-status-online" : "bg-agent-status-error"}`}
                        aria-hidden="true"
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-baseline gap-2 flex-wrap">
                          <span className="font-medium">{p.label}</span>
                          {/* Three verdicts, three renderings: an unreported answer is
                              neither "ready" nor "not ready" — those are both claims
                              about a measurement that never happened. */}
                          <Badge tone={p.ok === null ? "gray" : p.ok ? "green" : "red"}>
                            {p.ok === null ? "not reported" : p.ok ? "ready" : "not ready"}
                          </Badge>
                        </div>
                        {p.ok !== true && p.detail && (
                          <p className="text-muted-foreground">{p.detail}</p>
                        )}
                      </div>
                    </li>
                  ))}
                </ul>
              </ReadBoundary>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Workspace: the server's own lifetime counts ──────────────────── */}
        <SectionTabPanel
          label={tabLabel("workspace")}
          active={tab === "workspace"}
          className="space-y-4 focus-visible:outline-none"
        >
          <SettingsCard
            title="Workspace totals"
            description="Lifetime counts from GET /api/console/stats. These are the server's own counts, not this UI's."
          >
            <div className="py-3">
              <ReadBoundary
                what="workspace totals"
                error={data.statsError}
                empty={!stats}
                emptyState={
                  <NullDisclosure
                    what="totals"
                    why="the route has not answered for this view yet"
                  />
                }
                onRetry={onRefresh}
              >
                {stats ? (
                  <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
                    <Tile
                      icon={<Activity className="size-3.5" />}
                      value={num(stats.runs)}
                      label="runs"
                      title="Recorded runs on this Gateway, from GET /api/console/stats (total_runs)."
                    />
                    <Tile
                      icon={<Database className="size-3.5" />}
                      value={num(stats.threads)}
                      label="chats"
                      title="Conversations stored on this Gateway, from GET /api/console/stats (total_threads)."
                    />
                    <Tile
                      icon={<Monitor className="size-3.5" />}
                      value={stats.agents === null ? "not reported" : num(stats.agents)}
                      label="agent profiles"
                      title={
                        stats.agents === null
                          ? `Agent profiles: NOT REPORTED. ${stats.agentsReason ?? "GET /api/console/stats returned total_agents: null"}. This is a failed read, not zero profiles.`
                          : "Custom agent profiles, from GET /api/console/stats (total_agents). Zero means none are defined."
                      }
                    />
                    <Tile
                      icon={<Gauge className="size-3.5" />}
                      value={num(stats.tokens)}
                      label="tokens"
                      title="Model tokens billed to this workspace, from GET /api/console/stats (total_tokens)."
                    />
                  </div>
                ) : null}
              </ReadBoundary>
            </div>
          </SettingsCard>
        </SectionTabPanel>
      </div>
    </div>
  );
}
