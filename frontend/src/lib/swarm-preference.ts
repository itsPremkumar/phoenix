/**
 * Persistence for the composer's swarm mode.
 *
 * Mirrors `delegation-preference.ts`: the mode is an opt-in that spends tokens
 * and starts workers, so it defaults to **off** and is never sent as a literal
 * `false`.  The difference from delegation is that a swarm also carries a
 * *topology* (`auto`/`parallel`/`map_reduce`/...) and a *concurrency* ceiling,
 * so the preference is a small object rather than a single string.
 *
 * The three fields are reconciled independently against what the current
 * catalog actually offers, for the same reason as delegation: a deployment that
 * renames or removes a mode (or lowers the concurrency ceiling) must not come
 * back with the selector parked on a choice that resolves to nothing.
 */

export const SWARM_MODE_STORAGE_KEY = "alpha_swarm_mode";
export const SWARM_MODE_DEFAULT = "off" as const;

export type SwarmModePreference = {
  enabled: boolean;
  mode: string;
  concurrency: number;
};

import { readServerPreference, writeServerPreference, type StorageLike } from "./preferences";

export type { StorageLike };

const ALWAYS_VALID_MODES = new Set(["auto", "parallel", "map_reduce", "scatter_gather", "hierarchical", "debate", "ensemble", "coding_worktree", "read_fanout", "critical_path_split"]);

/** The modes the Gateway actually mounts (mirrors `SWARM_MODES` in TeamOps). */
export const KNOWN_SWARM_MODES: readonly string[] = [
  "auto", "parallel", "map_reduce", "scatter_gather", "hierarchical",
  "debate", "ensemble", "coding_worktree",
  "read_fanout", "critical_path_split",
];

/** Mode + human label, for the composer selector and the Team Ops surface. */
export const SWARM_MODES: readonly [string, string][] = [
  ["auto", "Auto — route from the goal and measured task graph"],
  ["parallel", "Parallel — independent tasks run together"],
  ["map_reduce", "Map→Reduce — split inputs, then combine results"],
  ["scatter_gather", "Scatter→Gather — broad exploration with a collection phase"],
  ["hierarchical", "Hierarchical — delegate planning through task levels"],
  ["debate", "Debate — independent positions challenge one another"],
  ["ensemble", "Ensemble — independent solutions feed a synthesis"],
  ["coding_worktree", "Coding Worktree - isolate coding workers in worktrees"],
  ["read_fanout", "Read Fanout - N read-only workers, safe to scale wide"],
  ["critical_path_split", "Critical Path Split - balance the longest branch"],
];

export function isSwarmModeShape(value: unknown): value is string {
  return typeof value === "string" && ALWAYS_VALID_MODES.has(value);
}

const SWARM_PREF_NS = "composer.swarm";
let cachedSwarmRaw: string | null = null;
let swarmHydrated = false;

/**
 * The event a failed server write publishes; see the delegation module's
 * counterpart. The adapter has already rolled its cached value back when this
 * fires, and the detail carries the same rollback so the composer's React
 * state can follow it instead of drifting from the store.
 */
export const SWARM_PREFERENCE_WRITE_FAILED_EVENT = "phoenix:swarm-preference-write-failed";

export interface SwarmWriteFailure {
  /** The Gateway's own reason for refusing the write. */
  reason: string;
  /** The preference the operator chose, which was not stored. */
  attempted: SwarmModePreference;
  /** The preference the store still holds; the optimistic value was rolled back to it. */
  previous: SwarmModePreference | null;
}

function failureReason(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  return String(error) || "the Gateway refused the write";
}

function reportWriteFailure(detail: SwarmWriteFailure): void {
  if (typeof window === "undefined") return;
  window.dispatchEvent(new CustomEvent(SWARM_PREFERENCE_WRITE_FAILED_EVENT, { detail }));
}

export async function hydrateSwarmPreference(): Promise<string | null> {
  swarmHydrated = true;
  const result = await readServerPreference<SwarmModePreference>(SWARM_PREF_NS);
  // Keep the current value when the read failed: "not measured" is not "off".
  if (!result.ok) return cachedSwarmRaw;
  const pref = result.value;
  cachedSwarmRaw = pref && typeof pref === "object" ? JSON.stringify(pref) : null;
  return cachedSwarmRaw;
}

const serverBackedSwarmStorage: StorageLike = {
  getItem(key: string): string | null {
    if (key !== SWARM_MODE_STORAGE_KEY) return null;
    if (!swarmHydrated && typeof window !== "undefined") {
      swarmHydrated = true;
      void hydrateSwarmPreference();
    }
    return cachedSwarmRaw;
  },
  setItem(key: string, value: string): void {
    if (key !== SWARM_MODE_STORAGE_KEY) return;
    const previous = cachedSwarmRaw;
    const attempted = parseSwarmPreference(value);
    cachedSwarmRaw = value;
    swarmHydrated = true;
    try {
      const parsed = JSON.parse(value) as Record<string, unknown>;
      void writeServerPreference(SWARM_PREF_NS, parsed, () => {
        cachedSwarmRaw = previous;
      }).catch((error: unknown) => {
        // The store is rolled back by the callback above; publish the same
        // rollback, with its reason, so the UI can drop its optimistic choice.
        reportWriteFailure({
          reason: failureReason(error),
          attempted: attempted ?? { enabled: false, mode: "auto", concurrency: 4 },
          previous: parseSwarmPreference(previous),
        });
      });
    } catch {
      cachedSwarmRaw = previous;
    }
  },
  removeItem(key: string): void {
    if (key !== SWARM_MODE_STORAGE_KEY) return;
    const previous = cachedSwarmRaw;
    cachedSwarmRaw = null;
    swarmHydrated = true;
    void writeServerPreference(SWARM_PREF_NS, { enabled: false, mode: "auto", concurrency: 4 }, () => {
      cachedSwarmRaw = previous;
    }).catch((error: unknown) => {
      reportWriteFailure({
        reason: failureReason(error),
        attempted: { enabled: false, mode: "auto", concurrency: 4 },
        previous: parseSwarmPreference(previous),
      });
    });
  },
};

export function defaultStorage(): StorageLike | null {
  if (typeof window === "undefined") return null;
  return serverBackedSwarmStorage;
}

/**
 * Parse one stored blob into a preference, refusing every invalid part.
 *
 * Shared with the write-failure path, which reports what the store still held
 * after a rejected write; a second hand-copied parser would let the two drift.
 */
export function parseSwarmPreference(raw: string | null | undefined): SwarmModePreference | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as Partial<SwarmModePreference>;
    if (typeof parsed !== "object" || parsed === null) return null;
    return {
      enabled: parsed.enabled === true,
      mode: isSwarmModeShape(parsed.mode) ? (parsed.mode as string) : "auto",
      concurrency: typeof parsed.concurrency === "number" && parsed.concurrency >= 0 && parsed.concurrency <= 1000
        ? Math.floor(parsed.concurrency)
        : 4,
    };
  } catch {
    return null;
  }
}

export function readStoredSwarmPreference(storage: StorageLike | null | undefined): SwarmModePreference | null {
  if (!storage) return null;
  try {
    return parseSwarmPreference(storage.getItem(SWARM_MODE_STORAGE_KEY));
  } catch {
    return null;
  }
}

export function storeSwarmPreference(storage: StorageLike | null | undefined, pref: SwarmModePreference): boolean {
  if (!storage) return false;
  try {
    if (!pref.enabled && pref.mode === "auto" && pref.concurrency === 4) {
      storage.removeItem(SWARM_MODE_STORAGE_KEY);
    } else {
      storage.setItem(SWARM_MODE_STORAGE_KEY, JSON.stringify(pref));
    }
    return true;
  } catch {
    return false;
  }
}

/** Whether a stored mode survives against the modes the current build offers. */
export function reconcileSwarmMode(stored: unknown, available: Iterable<string>): { mode: string; restored: boolean } {
  if (!isSwarmModeShape(stored)) return { mode: "auto", restored: false };
  const set = new Set(available);
  if (set.size === 0) return { mode: stored, restored: true };
  return set.has(stored) ? { mode: stored, restored: true } : { mode: "auto", restored: false };
}
