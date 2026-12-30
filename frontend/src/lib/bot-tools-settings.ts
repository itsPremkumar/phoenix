/**
 * Per-bot tools/skills and plugins settings.
 *
 * Routes (the Gateway owns the defaults; this client never invents one):
 *
 *   GET/PUT /api/bots/{name}/settings/tools
 *     value: { enabled_toolsets?: string[], enabled_tools?: string[] }
 *   GET/PUT /api/bots/{name}/settings/plugins
 *     value: { enabled?: string[] }
 *
 * Honesty rules, the same ones the bot detail page enforces:
 *
 *   - **absent is `null`**, never `[]`. A field the Gateway did not send is
 *     "not reported" and must not render as "nothing is enabled" — those lead
 *     to opposite decisions when an operator is auditing a bot.
 *   - **a sent-empty list stays `[]`** — the server did answer, and the answer
 *     was "none".
 *   - **unknown enum / list entries survive verbatim**; no name is trimmed
 *     away or snapped to a known one.
 *   - **a save never sends a list it was not given.** `null` fields are
 *     omitted from the PUT body rather than written as an empty selection.
 */

import { asRecord, first, optNum, optStr } from "./api-envelope";
import { get, send } from "./http";

/* -------------------------------------------------------------------------- */
/* Types                                                                      */
/* -------------------------------------------------------------------------- */

export interface ToolsSettingsValue {
  /** `null` when the Gateway did not report the list. */
  enabled_toolsets: string[] | null;
  /** The bot's enabled skills. `null` when the Gateway did not report it. */
  enabled_tools: string[] | null;
}

export interface ToolsSettings {
  /** The settings section the server answered for, verbatim. */
  section: string | null;
  value: ToolsSettingsValue;
  /** The server's optimistic-concurrency version; `null` when omitted. */
  version: number | null;
  updated_at: string | null;
}

export interface PluginsSettingsValue {
  /** `null` when the Gateway did not report the list. */
  enabled: string[] | null;
}

export interface PluginsSettings {
  section: string | null;
  value: PluginsSettingsValue;
  version: number | null;
  updated_at: string | null;
}

/** Whether one plugin/toolset/skill is enabled, per the server's answer. */
export type ReportedState = "enabled" | "disabled" | "not reported";

/* -------------------------------------------------------------------------- */
/* Tolerant readers                                                           */
/* -------------------------------------------------------------------------- */

/**
 * A list of names, or `null` when the server sent no list.
 *
 * An array is the server's answer even when empty, so `[]` survives. Entries
 * that are not strings are dropped rather than stringified: `[3]` must not
 * become the plugin named `"3"`.
 */
function stringList(value: unknown): string[] | null {
  if (!Array.isArray(value)) return null;
  return value.filter((entry): entry is string => typeof entry === "string");
}

/**
 * The settings envelope, tolerating a `{data: {...}}` wrapper and a value sent
 * as a JSON string (both are shapes the Rust handlers have used elsewhere).
 */
function envelope(raw: unknown): Record<string, unknown> {
  const rec = asRecord(raw);
  if (rec === null) return {};
  const data = asRecord(rec["data"]);
  if (
    data !== null &&
    rec["value"] === undefined &&
    rec["section"] === undefined &&
    rec["version"] === undefined &&
    rec["updated_at"] === undefined
  ) {
    return data;
  }
  return rec;
}

/** The `value` object (or the envelope itself when `value` is absent). */
function valueRecord(env: Record<string, unknown>): Record<string, unknown> {
  let value = env["value"];
  if (typeof value === "string") {
    try {
      value = JSON.parse(value);
    } catch {
      value = null;
    }
  }
  return asRecord(value) ?? env;
}

/** Map `GET /api/bots/{name}/settings/tools` (exported for tests). */
export function normalizeToolsSettings(raw: unknown): ToolsSettings {
  const env = envelope(raw);
  const value = valueRecord(env);
  return {
    section: optStr(env["section"]),
    value: {
      // Alternate key spellings are accepted so an envelope rename cannot make
      // the panel claim "not reported" over a payload that carried the list.
      enabled_toolsets: stringList(first(value, ["enabled_toolsets", "toolsets"])),
      enabled_tools: stringList(first(value, ["enabled_tools", "tools"])),
    },
    version: optNum(env["version"], { coerce: true }),
    updated_at: optStr(env["updated_at"]),
  };
}

/** Map `GET /api/bots/{name}/settings/plugins` (exported for tests). */
export function normalizePluginsSettings(raw: unknown): PluginsSettings {
  const env = envelope(raw);
  const value = valueRecord(env);
  return {
    section: optStr(env["section"]),
    value: {
      enabled: stringList(first(value, ["enabled", "plugins"])),
    },
    version: optNum(env["version"], { coerce: true }),
    updated_at: optStr(env["updated_at"]),
  };
}

/* -------------------------------------------------------------------------- */
/* Writes                                                                     */
/* -------------------------------------------------------------------------- */

function botPath(name: string, section: "tools" | "plugins"): string {
  return `/bots/${encodeURIComponent(name)}/settings/${section}`;
}

/**
 * The PUT `value` for tools/settings: only the lists the caller actually has.
 * A `null` list is omitted, never sent as `[]`.
 */
export function toolsSettingsPayload(value: ToolsSettingsValue): Record<string, unknown> {
  const payload: Record<string, unknown> = {};
  if (value.enabled_toolsets !== null) payload["enabled_toolsets"] = value.enabled_toolsets;
  if (value.enabled_tools !== null) payload["enabled_tools"] = value.enabled_tools;
  return payload;
}

/** The PUT `value` for plugins/settings: omitted when no list was reported. */
export function pluginsSettingsPayload(value: PluginsSettingsValue): Record<string, unknown> {
  return value.enabled === null ? {} : { enabled: value.enabled };
}

function writeBody(
  value: Record<string, unknown>,
  version: number | null | undefined,
): Record<string, unknown> {
  // `expected_version` is only sent when known: a fabricated version would
  // either be refused or, worse, win a lost update.
  return version === undefined || version === null
    ? { value }
    : { value, expected_version: version };
}

export async function fetchToolsSettings(name: string): Promise<ToolsSettings> {
  return normalizeToolsSettings(await get(botPath(name, "tools")));
}

export async function saveToolsSettings(
  name: string,
  value: ToolsSettingsValue,
  version?: number | null,
): Promise<ToolsSettings> {
  const raw = await send(
    botPath(name, "tools"),
    "PUT",
    writeBody(toolsSettingsPayload(value), version),
  );
  return normalizeToolsSettings(raw);
}

export async function fetchPluginsSettings(name: string): Promise<PluginsSettings> {
  return normalizePluginsSettings(await get(botPath(name, "plugins")));
}

export async function savePluginsSettings(
  name: string,
  value: PluginsSettingsValue,
  version?: number | null,
): Promise<PluginsSettings> {
  const raw = await send(
    botPath(name, "plugins"),
    "PUT",
    writeBody(pluginsSettingsPayload(value), version),
  );
  return normalizePluginsSettings(raw);
}

/* -------------------------------------------------------------------------- */
/* Selection helpers shared by the panels                                     */
/* -------------------------------------------------------------------------- */

/**
 * Content equality of two reported selections. Order is the server's business,
 * not a change. `null` equals only `null`: an unreported list is not the same
 * fact as a reported empty one.
 */
export function sameSelection(a: readonly string[] | null, b: readonly string[] | null): boolean {
  if (a === null || b === null) return a === b;
  const left = new Set(a);
  const right = new Set(b);
  if (left.size !== right.size) return false;
  for (const item of left) if (!right.has(item)) return false;
  return true;
}

export interface SelectionDiff {
  /** `false` means there is nothing to save. */
  changed: boolean;
  added: string[];
  removed: string[];
}

/**
 * What a draft would change relative to the last server-confirmed list.
 *
 * An unreported baseline (`null`) compared with an untouched empty draft is
 * NOT a change: the operator has not said anything yet, so the panel must not
 * turn "not reported" into a saved `[]` merely by rendering.
 */
export function selectionDiff(
  baseline: readonly string[] | null,
  draft: readonly string[] | null,
): SelectionDiff {
  const base = new Set(baseline ?? []);
  const next = new Set(draft ?? []);
  const added = [...next].filter((item) => !base.has(item));
  const removed = [...base].filter((item) => !next.has(item));
  return { changed: added.length > 0 || removed.length > 0, added, removed };
}

/** Apply one toggle. A `null` baseline contributes no names of its own. */
export function toggleSelection(
  current: readonly string[] | null,
  item: string,
  enabled: boolean,
): string[] {
  const next = new Set(current ?? []);
  if (enabled) next.add(item);
  else next.delete(item);
  return [...next];
}

/** What the server reported for one name — never "enabled" by assumption. */
export function reportedState(enabled: readonly string[] | null, item: string): ReportedState {
  if (enabled === null) return "not reported";
  return enabled.includes(item) ? "enabled" : "disabled";
}

/**
 * The catalogue plus every stored name the catalogue omitted, in that order.
 * A stored selection is never hidden just because the available list shrank.
 */
export function mergeNames(
  available: readonly string[],
  selected: readonly string[] | null,
): string[] {
  const merged = [...available];
  for (const name of selected ?? []) if (!merged.includes(name)) merged.push(name);
  return merged;
}

/* -------------------------------------------------------------------------- */
/* Skill install availability                                                 */
/* -------------------------------------------------------------------------- */

export interface InstallAvailability {
  available: boolean;
  /** Why install is unavailable, or `null` when it is. */
  reason: string | null;
}

/**
 * Whether a skill installer is wired in this build.
 *
 * The repo's install route is `installSkill` (`POST /skills/install`) in
 * `lib/skills.ts`. A surface that has no installer must say so and disable the
 * action; it must never render an install button that quietly does nothing or
 * claim a skill was installed without the server's answer.
 */
export function installAvailability(installer: unknown): InstallAvailability {
  if (typeof installer === "function") return { available: true, reason: null };
  return {
    available: false,
    reason: "No skill install route is wired in this build, so nothing can be installed from here.",
  };
}
