import { optStr as envelopeOptStr, optBool, optNum, text } from "./api-envelope";
import { num, type Rec, rec } from "./coerce";
import { get } from "./http";

/** Wired/excluded counts for one manifest section (tools, routers, ...). */
export interface ClassCoverage {
  total: number;
  wired: number;
  intentionally_unwired: number;
  excluded: number;
}

/** One opt-in capability from backend alpha.capabilities.catalog. */
interface CapabilityStatus {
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
interface AutonomyStatus {
  reported: boolean;
  enabled: boolean | null;
  started_at: number | null;
  loops: AutonomyLoopStatus[];
}

interface EventBusStatus {
  reported: boolean;
  enabled: boolean | null;
  published: number | null;
  dropped_total: number | null;
  subscribers: number | null;
}

interface PeerNetworkSummary {
  reported: boolean;
  enabled: boolean | null;
}

/**
 * One plugin lifecycle row from the Rust host's
 * `GET /ops/integration-health -> {data: [...]}`.
 *
 * `state` is the server's own word, preserved verbatim. Permission and
 * dependency lists are measured lists: an empty array means the server said
 * "none", never that it failed to say anything.
 */
interface IntegrationPluginStatus {
  plugin: string;
  state: string;
  category: string | null;
  dependencies: string[];
  capabilities: string[];
  requested_permissions: string[];
  granted_permissions: string[];
  failure_reason: string | null;
}

export interface IntegrationHealth {
  /**
   * `null` = the endpoint did not report a manifest read (the Rust host
   * reports plugin lifecycle rows only). `false` would be the claim "the
   * manifest is missing", which nothing measured.
   */
  manifest_found: boolean | null;
  manifest_version: string | null;
  coverage: Record<string, ClassCoverage>;
  /**
   * True when the payload carried a coverage block at all. The Rust host's
   * plugin-row answer carries none, and `coverage: {}` from it must not be
   * counted as "zero coverage classes measured".
   */
  coverage_reported: boolean;
  autonomy: AutonomyStatus;
  event_bus: EventBusStatus;
  peer_network: PeerNetworkSummary;
  capabilities: CapabilityStatus[];
  /** True when the payload carried a capability catalog at all (even an empty one). */
  capabilities_reported: boolean;
  unwired: string[];
  generated_at: string | null;
  /** Plugin lifecycle rows from `{data: [...]}`; `null` = no list was sent. */
  plugins: IntegrationPluginStatus[] | null;
}

interface PluginHealthStatus {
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
  const loops = Object.entries(rec(autonomy["loops"])).map(([id, value]) => {
    const loop = rec(value);
    return {
      id,
      description: optStr(loop["description"]),
      enabled: Boolean(loop["enabled"]),
      running: optBool(loop["running"]),
      parked: optBool(loop["parked"]),
      park_reason: optStr(loop["park_reason"]),
      runs: optNum(loop["runs"]),
      failures: optNum(loop["failures"]),
      last_run_at: optNum(loop["last_run_at"]),
      last_duration_seconds: optNum(loop["last_duration_seconds"]),
      last_error: optStr(loop["last_error"]),
      last_summary: optStr(loop["last_summary"]),
      task_alive: optBool(loop["task_alive"]),
    };
  });
  return {
    reported: true,
    enabled: optBool(autonomy["enabled"]),
    started_at: optNum(autonomy["started_at"]),
    loops: loops.sort((a, b) => a.id.localeCompare(b.id)),
  };
}

function toEventBus(raw: unknown): EventBusStatus {
  if (raw === undefined || raw === null || typeof raw !== "object") {
    return {
      reported: false,
      enabled: null,
      published: null,
      dropped_total: null,
      subscribers: null,
    };
  }
  const bus = rec(raw);
  return {
    reported: true,
    enabled: optBool(bus["enabled"]),
    published: optNum(bus["published"]),
    dropped_total: optNum(bus["dropped_total"]),
    // `subscribers` is a list; its length is the only thing the header can say.
    subscribers: Array.isArray(bus["subscribers"])
      ? bus["subscribers"].length
      : optNum(bus["subscribers"]),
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
  return { reported: true, enabled: optBool(rec(raw)["enabled"]) };
}

function stringList(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === "string")
    : [];
}

function toPluginStatus(raw: unknown): IntegrationPluginStatus {
  const row = rec(raw);
  return {
    plugin: optStr(row["plugin"]),
    state: envelopeOptStr(row["state"]) ?? "not reported",
    category: envelopeOptStr(row["category"]),
    dependencies: stringList(row["dependencies"]),
    capabilities: stringList(row["capabilities"]),
    requested_permissions: stringList(row["requested_permissions"]),
    granted_permissions: stringList(row["granted_permissions"]),
    failure_reason: envelopeOptStr(row["failure_reason"]),
  };
}

/** Full wiring picture: manifest coverage, autonomy loops, event bus, capabilities. */
export async function fetchIntegrationHealth(): Promise<IntegrationHealth> {
  const d = await get<Rec>("/ops/integration-health");

  // The Rust host answers `{data: [plugin lifecycle rows]}`; the older Gateway
  // envelope carried manifest/autonomy/capability blocks instead. A `data`
  // list means this is the plugin-row contract, where every manifest-shaped
  // field is simply not reported.
  const rows = Array.isArray(d["data"]) ? d["data"] : null;

  const coverage: Record<string, ClassCoverage> = {};
  const coverageReported =
    d["coverage"] !== null && typeof d["coverage"] === "object" && !Array.isArray(d["coverage"]);
  const rawCoverage = rec(d["coverage"]);
  for (const [section, value] of Object.entries(rawCoverage)) {
    const c = rec(value);
    coverage[section] = {
      total: num(c["total"]),
      wired: num(c["wired"]),
      intentionally_unwired: num(c["intentionally_unwired"]),
      excluded: num(c["excluded"]),
    };
  }

  const capsRecord =
    d["capabilities"] !== null &&
    typeof d["capabilities"] === "object" &&
    !Array.isArray(d["capabilities"])
      ? (d["capabilities"] as Rec)
      : null;
  const capabilities: CapabilityStatus[] = Object.entries(capsRecord ?? {})
    .map(([id, value]) => {
      const c = rec(value);
      return {
        id,
        enabled: Boolean(c["enabled"]),
        loadable: Boolean(c["loadable"]),
        module: text(c["module"]),
        target: text(c["target"]),
        kind: text(c["kind"], "engine"),
        description: text(c["description"]),
        error: c["error"] === undefined ? undefined : text(c["error"]),
      };
    })
    .sort((a, b) => a.id.localeCompare(b.id));

  const manifestFound: boolean | null =
    typeof d["manifest_found"] === "boolean"
      ? d["manifest_found"]
      : // Plugin-row payloads never carry a manifest read: null, not false.
        // The legacy envelope treated a missing flag as a failed read.
        rows === null
        ? false
        : null;

  return {
    manifest_found: manifestFound,
    manifest_version: envelopeOptStr(d["manifest_version"]),
    coverage,
    coverage_reported: coverageReported,
    autonomy: toAutonomy(d["autonomy"]),
    event_bus: toEventBus(d["event_bus"]),
    peer_network: toPeerNetwork(d["peer_network"]),
    capabilities,
    capabilities_reported: capsRecord !== null,
    unwired: Array.isArray(d["unwired"]) ? (d["unwired"] as unknown[]).map(String) : [],
    generated_at: envelopeOptStr(d["generated_at"]),
    plugins: rows === null ? null : rows.map(toPluginStatus),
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
  if (!Array.isArray(payload["data"])) {
    throw new Error("GET /plugins returned no plugin inventory");
  }
  const healthListAvailable = Array.isArray(payload["health"]);
  if (payload["health"] !== undefined && !healthListAvailable) {
    throw new Error("GET /plugins returned an invalid plugin health list");
  }
  if (
    typeof payload["health_available"] === "boolean" &&
    payload["health_available"] !== healthListAvailable &&
    (payload["health_available"] ||
      (Array.isArray(payload["health"]) && payload["health"].length > 0))
  ) {
    throw new Error("GET /plugins returned inconsistent plugin health availability");
  }
  const healthReported =
    typeof payload["health_available"] === "boolean"
      ? payload["health_available"]
      : healthListAvailable;
  const healthById = new Map<string, PluginHealthStatus>();
  if (Array.isArray(payload["health"])) {
    for (const raw of payload["health"]) {
      const item = rec(raw);
      if (typeof item["healthy"] !== "boolean") {
        throw new Error("GET /plugins returned an invalid plugin health result");
      }
      healthById.set(requiredString(item["id"], "plugin health ID"), {
        healthy: item["healthy"],
        message: optionalString(item["message"], "plugin health message"),
      });
    }
  }

  const plugins = payload["data"]
    .map((raw): PluginInventoryItem => {
      const item = rec(raw);
      const category = item["category"];
      let parsedCategory: PluginInventoryItem["category"] = null;
      if (category !== undefined && category !== null) {
        const value = rec(category);
        parsedCategory = {
          category: requiredString(value["category"], "plugin category"),
          subcategory: requiredString(value["subcategory"], "plugin subcategory"),
        };
      }
      const id = requiredString(item["id"], "plugin ID");
      return {
        id,
        version: requiredString(item["version"], "plugin version"),
        state: requiredString(item["state"], "plugin state"),
        category: parsedCategory,
        dependencies: requiredStringList(item["dependencies"], "plugin dependencies"),
        capabilities: requiredStringList(item["capabilities"], "plugin capabilities"),
        requested_permissions: requiredStringList(
          item["requested_permissions"],
          "requested plugin permissions",
        ),
        granted_permissions: requiredStringList(
          item["granted_permissions"],
          "granted plugin permissions",
        ),
        failure_reason: optionalString(item["failure_reason"], "plugin failure reason"),
        health: healthById.get(id) ?? null,
      };
    })
    .sort((a, b) => a.id.localeCompare(b.id));
  return { plugins, health_reported: healthReported };
}
