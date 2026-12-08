import { get } from "./http";
import { optStr as envelopeOptStr, optNum, optBool } from "./api-envelope";

type Rec = Record<string, unknown>;

function rec(v: unknown): Rec {
  return v && typeof v === "object" ? (v as Rec) : {};
}

function num(v: unknown, fallback = 0): number {
  const n = Number(v);
  return Number.isFinite(n) ? n : fallback;
}

/** Wired/excluded counts for one manifest section (tools, routers, ...). */
export interface ClassCoverage {
  total: number;
  wired: number;
  intentionally_unwired: number;
  excluded: number;
}

/** One opt-in capability from backend alpha.capabilities.catalog. */
export interface CapabilityStatus {
  id: string;
  enabled: boolean;
  loadable: boolean;
  module: string;
  target: string;
  kind: string;
  description: string;
  error?: string | undefined;
}

/**
 * One background loop's measured runtime state, from
 * `GET /ops/integration-health -> autonomy.loops.<id>`.
 *
 * Every counter is `number | null`. The Gateway sends real zeroes for a loop
 * that has simply never run, and omits a field entirely on a build that does not
 * report it; those are different claims and collapsing them is how "0 runs"
 * starts meaning "we did not measure".
 *
 * `enabled` is the one that matters most. `coverage.loops` is a *manifest* fact
 * (is the loop declared and wired), and all eight loops reading `8 / 8 wired`
 * with a green "complete" badge said nothing at all about whether any of them
 * is switched on. On the measured deployment all eight are `enabled: false`.
 */
export interface AutonomyLoopStatus {
  id: string;
  description: string;
  enabled: boolean;
  running: boolean | null;
  parked: boolean | null;
  park_reason: string;
  runs: number | null;
  failures: number | null;
  last_run_at: number | null;
  last_duration_seconds: number | null;
  last_error: string;
  last_summary: string;
  task_alive: boolean | null;
}

/**
 * `reported` is the distinction the UI needs and a bare object cannot carry:
 * false means the payload had no `autonomy` key (nothing was measured), true
 * means the server measured and answered — possibly with an empty loop set.
 */
export interface AutonomyStatus {
  reported: boolean;
  enabled: boolean | null;
  started_at: number | null;
  loops: AutonomyLoopStatus[];
}

export interface EventBusStatus {
  reported: boolean;
  enabled: boolean | null;
  published: number | null;
  dropped_total: number | null;
  subscribers: number | null;
}

export interface PeerNetworkSummary {
  reported: boolean;
  enabled: boolean | null;
}

export interface IntegrationHealth {
  manifest_found: boolean;
  manifest_version: string;
  coverage: Record<string, ClassCoverage>;
  autonomy: AutonomyStatus;
  event_bus: EventBusStatus;
  peer_network: PeerNetworkSummary;
  capabilities: CapabilityStatus[];
  unwired: string[];
  generated_at: string;
}

export interface PluginHealthStatus {
  healthy: boolean;
  message: string | null;
}

export interface PluginInventoryItem {
  id: string;
  version: string;
  state: string;
  category: { category: string; subcategory: string } | null;
  dependencies: string[];
  capabilities: string[];
  requested_permissions: string[];
  granted_permissions: string[];
  failure_reason: string | null;
  health: PluginHealthStatus | null;
}

export interface PluginInventory {
  plugins: PluginInventoryItem[];
  health_reported: boolean;
}

/**
 * This mapper's string cells are non-nullable: every non-string paints `""`.
 * That is the one historical divergence from the canonical nullable reader,
 * expressed with the envelope's explicit `fallback` instead of a local copy.
 */
const optStr = (v: unknown): string => envelopeOptStr(v, { fallback: "" });

/**
 * Parse `autonomy` into per-loop rows.
 *
 * The previous mapper kept the whole block as an opaque `Record<string, unknown>`
 * that no view ever read, so ~110 measured fields — including whether every loop
 * is switched off — reached the client and were then dropped on the floor.
 */
function toAutonomy(raw: unknown): AutonomyStatus {
  if (raw === undefined || raw === null || typeof raw !== "object") {
    return { reported: false, enabled: null, started_at: null, loops: [] };
  }
  const autonomy = rec(raw);
  const loops = Object.entries(rec(autonomy.loops)).map(([id, value]) => {
    const loop = rec(value);
    return {
      id,
      description: optStr(loop.description),
      enabled: Boolean(loop.enabled),
      running: optBool(loop.running),
      parked: optBool(loop.parked),
      park_reason: optStr(loop.park_reason),
      runs: optNum(loop.runs),
      failures: optNum(loop.failures),
      last_run_at: optNum(loop.last_run_at),
      last_duration_seconds: optNum(loop.last_duration_seconds),
      last_error: optStr(loop.last_error),
      last_summary: optStr(loop.last_summary),
      task_alive: optBool(loop.task_alive),
    };
  });
  return {
    reported: true,
    enabled: optBool(autonomy.enabled),
    started_at: optNum(autonomy.started_at),
    loops: loops.sort((a, b) => a.id.localeCompare(b.id)),
  };
}

function toEventBus(raw: unknown): EventBusStatus {
  if (raw === undefined || raw === null || typeof raw !== "object") {
    return { reported: false, enabled: null, published: null, dropped_total: null, subscribers: null };
  }
  const bus = rec(raw);
  return {
    reported: true,
    enabled: optBool(bus.enabled),
    published: optNum(bus.published),
    dropped_total: optNum(bus.dropped_total),
    // `subscribers` is a list; its length is the only thing the header can say.
    subscribers: Array.isArray(bus.subscribers) ? bus.subscribers.length : optNum(bus.subscribers),
  };
}

/**
 * Only the on/off flag. The rest of the block is the peer network's identity
 * card, pairing secret and filesystem paths — the `peer_network` view owns
 * those, and a credentials surface must not be duplicated into a wiring panel.
 */
function toPeerNetwork(raw: unknown): PeerNetworkSummary {
  if (raw === undefined || raw === null || typeof raw !== "object") {
    return { reported: false, enabled: null };
  }
  return { reported: true, enabled: optBool(rec(raw).enabled) };
}

/** Full wiring picture: manifest coverage, autonomy loops, event bus, capabilities. */
export async function fetchIntegrationHealth(): Promise<IntegrationHealth> {
  const d = await get<Rec>("/ops/integration-health");

  const coverage: Record<string, ClassCoverage> = {};
  const rawCoverage = rec(d.coverage);
  for (const [section, value] of Object.entries(rawCoverage)) {
    const c = rec(value);
    coverage[section] = {
      total: num(c.total),
      wired: num(c.wired),
      intentionally_unwired: num(c.intentionally_unwired),
      excluded: num(c.excluded),
    };
  }

  const rawCaps = rec(d.capabilities);
  const capabilities: CapabilityStatus[] = Object.entries(rawCaps)
    .map(([id, value]) => {
      const c = rec(value);
      return {
        id,
        enabled: Boolean(c.enabled),
        loadable: Boolean(c.loadable),
        module: String(c.module ?? ""),
        target: String(c.target ?? ""),
        kind: String(c.kind ?? "engine"),
        description: String(c.description ?? ""),
        error: c.error === undefined ? undefined : String(c.error),
      };
    })
    .sort((a, b) => a.id.localeCompare(b.id));

  return {
    manifest_found: Boolean(d.manifest_found),
    manifest_version: String(d.manifest_version ?? ""),
    coverage,
    autonomy: toAutonomy(d.autonomy),
    event_bus: toEventBus(d.event_bus),
    peer_network: toPeerNetwork(d.peer_network),
    capabilities,
    unwired: Array.isArray(d.unwired) ? (d.unwired as unknown[]).map(String) : [],
    generated_at: String(d.generated_at ?? ""),
  };
}

function requiredString(value: unknown, field: string): string {
  if (typeof value !== "string") {
    throw new Error(`GET /plugins returned an invalid ${field}`);
  }
  return value;
}

function optionalString(value: unknown, field: string): string | null {
  if (value === undefined || value === null) return null;
  if (typeof value !== "string") {
    throw new Error(`GET /plugins returned an invalid ${field}`);
  }
  return value;
}

function requiredStringList(value: unknown, field: string): string[] {
  if (!Array.isArray(value) || value.some((entry) => typeof entry !== "string")) {
    throw new Error(`GET /plugins returned an invalid ${field}`);
  }
  return [...value];
}

/** Read the Rust host's live startup inventory and bounded runtime health. */
export async function fetchPluginInventory(): Promise<PluginInventory> {
  const payload = await get<Rec>("/plugins");
  if (!Array.isArray(payload.data)) {
    throw new Error("GET /plugins returned no plugin inventory");
  }
  const healthListAvailable = Array.isArray(payload.health);
  if (payload.health !== undefined && !healthListAvailable) {
    throw new Error("GET /plugins returned an invalid plugin health list");
  }
  if (typeof payload.health_available === "boolean"
    && payload.health_available !== healthListAvailable
    && (payload.health_available || (Array.isArray(payload.health) && payload.health.length > 0))) {
    throw new Error("GET /plugins returned inconsistent plugin health availability");
  }
  const healthReported = typeof payload.health_available === "boolean"
    ? payload.health_available
    : healthListAvailable;
  const healthById = new Map<string, PluginHealthStatus>();
  if (Array.isArray(payload.health)) {
    for (const raw of payload.health) {
      const item = rec(raw);
      if (typeof item.healthy !== "boolean") {
        throw new Error("GET /plugins returned an invalid plugin health result");
      }
      healthById.set(requiredString(item.id, "plugin health ID"), {
        healthy: item.healthy,
        message: optionalString(item.message, "plugin health message"),
      });
    }
  }

  const plugins = payload.data.map((raw): PluginInventoryItem => {
    const item = rec(raw);
    const category = item.category;
    let parsedCategory: PluginInventoryItem["category"] = null;
    if (category !== undefined && category !== null) {
      const value = rec(category);
      parsedCategory = {
        category: requiredString(value.category, "plugin category"),
        subcategory: requiredString(value.subcategory, "plugin subcategory"),
      };
    }
    const id = requiredString(item.id, "plugin ID");
    return {
      id,
      version: requiredString(item.version, "plugin version"),
      state: requiredString(item.state, "plugin state"),
      category: parsedCategory,
      dependencies: requiredStringList(item.dependencies, "plugin dependencies"),
      capabilities: requiredStringList(item.capabilities, "plugin capabilities"),
      requested_permissions: requiredStringList(item.requested_permissions, "requested plugin permissions"),
      granted_permissions: requiredStringList(item.granted_permissions, "granted plugin permissions"),
      failure_reason: optionalString(item.failure_reason, "plugin failure reason"),
      health: healthById.get(id) ?? null,
    };
  }).sort((a, b) => a.id.localeCompare(b.id));
  return { plugins, health_reported: healthReported };
}
