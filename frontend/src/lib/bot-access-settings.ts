/**
 * Per-bot access settings: providers & keys and safety & approvals.
 *
 * Two routes, one shape each:
 *
 *   GET/PUT /api/bots/{name}/settings/providers
 *     value { routing?: [object], fallbacks?: [string], pools?: [object] }
 *   GET/PUT /api/bots/{name}/settings/safety
 *     value { approval_mode?: "smart"|"manual"|"off", guardrails?: object }
 *
 * The server REDACTES provider secrets before answering, and this client keeps
 * that promise on both ends:
 *
 *   - **Nothing secret is displayed.** Routing/pool entries are reduced to a
 *     provider id plus an optional status for the read-only account list; the
 *     raw objects never reach the UI.
 *   - **Nothing secret is sent back.** Entries are sanitised on read *and*
 *     again when a payload is built, so a key-shaped field cannot round-trip
 *     even if a broken server echoed one.
 *
 * The parsers are deliberately tolerant about envelopes (`{value: ...}` or a
 * bare value) and about entry shapes (a string provider id or an object using
 * `provider` / `provider_id` / `id` / `name`), because the parallel backend may
 * settle on either spelling. Absence is preserved as `null` — never defaulted
 * to `[]`, `{}`, `"smart"` or `"off"`; a Gateway that did not report a setting
 * must not read as one that chose a value.
 */

import { asRecord } from "./api-envelope";
import { get, send } from "./http";

/* ── Approval modes ─────────────────────────────────────────────────────── */

export const APPROVAL_MODES = ["smart", "manual", "off"] as const;
export type ApprovalMode = (typeof APPROVAL_MODES)[number];

/** One line per mode, rendered beside the picker (and pinned by tests). */
export const APPROVAL_MODE_EXPLANATIONS: Record<ApprovalMode, string> = {
  smart: "Approves routine steps itself and pauses only for risky or irreversible actions.",
  manual: "Pauses for your approval before every action that can change something.",
  off: "Runs without asking; nothing is gated on approval.",
};

export function isApprovalMode(value: string): value is ApprovalMode {
  return (APPROVAL_MODES as readonly string[]).includes(value);
}

/** The mode verbatim, or "not reported" when the server omitted it. */
export function approvalModeLabel(mode: string | null): string {
  if (mode === null) return "not reported";
  return isApprovalMode(mode) ? mode : `${mode} (unknown to this build)`;
}

/* ── Secret hygiene ─────────────────────────────────────────────────────── */

/**
 * Field names that carry a credential. `key_env`, `key_id` and `key_name` are
 * deliberately exempt: they name where a key lives, they are not the key.
 */
function isSecretField(name: string): boolean {
  const n = name.toLowerCase();
  if (n === "key_env" || n === "key_id" || n === "key_name") return false;
  return (
    n === "key" ||
    n === "auth" ||
    /(^|_)(api_?key|secret|token|password|passwd|credential|credentials|authorization|bearer)($|_)/.test(n)
  );
}

/** A value that looks like a raw provider key, whatever field it hides in. */
const RAW_KEY_VALUE = /^(?:sk|pk|rk|ak)-[A-Za-z0-9_-]{8,}$|^xox[abp]-[A-Za-z0-9-]{8,}$|^gh[pousr]_[A-Za-z0-9]{8,}$|^glpat-[A-Za-z0-9_-]{8,}$/;

function looksLikeRawKey(value: string): boolean {
  return RAW_KEY_VALUE.test(value.trim());
}

/**
 * Recursively drop credential-shaped fields and raw-key-shaped strings.
 *
 * Depth is bounded: the settings value is a small document, and an adversarial
 * cyclic payload is not worth a stack overflow.
 */
function sanitize(value: unknown, depth = 0): unknown {
  if (depth > 6) return undefined;
  if (Array.isArray(value)) {
    return value.map((item) => sanitize(item, depth + 1)).filter((item) => item !== undefined);
  }
  const rec = asRecord(value);
  if (rec === null) {
    if (typeof value === "string" && looksLikeRawKey(value)) return undefined;
    return value;
  }
  const out: Record<string, unknown> = {};
  for (const [key, entry] of Object.entries(rec)) {
    if (isSecretField(key)) continue;
    const clean = sanitize(entry, depth + 1);
    if (clean !== undefined) out[key] = clean;
  }
  return out;
}

function sanitizedRecord(value: Record<string, unknown>): Record<string, unknown> {
  const clean = sanitize(value);
  return asRecord(clean) ?? {};
}

/* ── Providers & keys ───────────────────────────────────────────────────── */

export interface ProviderEntry {
  /** The provider id, or "" for an entry the server sent without one. */
  id: string;
  /** The sanitized server object, preserved so a reorder does not drop fields. */
  raw: Record<string, unknown>;
}

export interface ProviderAccount {
  id: string;
  /** A status the server actually reported, or null. Never inferred. */
  status: string | null;
}

export interface ProviderSettings {
  /** null = the Gateway did not report a routing order (distinct from []). */
  routing: ProviderEntry[] | null;
  fallbacks: string[] | null;
  pools: ProviderEntry[] | null;
}

export interface ProviderSettingsDraft {
  routing: ProviderEntry[] | null;
  fallbacks: string[] | null;
  pools: ProviderEntry[] | null;
}

export interface ProviderSettingsPayload {
  routing?: Record<string, unknown>[];
  fallbacks?: string[];
  pools?: Record<string, unknown>[];
}

const PROVIDER_ID_KEYS = ["provider", "provider_id", "id", "name"] as const;
const PROVIDER_STATUS_KEYS = ["status", "state", "health"] as const;

function entryId(raw: Record<string, unknown>): string {
  for (const key of PROVIDER_ID_KEYS) {
    const value = raw[key];
    if (typeof value === "string" && value.trim()) return value;
  }
  return "";
}

function entryStatus(raw: Record<string, unknown>): string | null {
  for (const key of PROVIDER_STATUS_KEYS) {
    const value = raw[key];
    if (typeof value === "string" && value.trim()) return value;
  }
  return null;
}

/** `{value: {...}}` or a bare value; anything else is passed through. */
function settingsValue(body: unknown): unknown {
  const rec = asRecord(body);
  if (rec !== null && "value" in rec) return rec["value"];
  return body;
}

function normalizeEntries(value: unknown): ProviderEntry[] | null {
  if (!Array.isArray(value)) return null;
  const entries: ProviderEntry[] = [];
  for (const item of value) {
    if (typeof item === "string") {
      // A bare id is the most tolerant reading of an object list.
      const raw = sanitizedRecord({ provider: item });
      entries.push({ id: entryId(raw), raw });
      continue;
    }
    const rec = asRecord(item);
    if (rec === null) continue;
    const raw = sanitizedRecord(rec);
    entries.push({ id: entryId(raw), raw });
  }
  return entries;
}

function normalizeFallbacks(value: unknown): string[] | null {
  if (!Array.isArray(value)) return null;
  return value.filter((item): item is string => typeof item === "string");
}

export function normalizeProviderSettings(body: unknown): ProviderSettings {
  const value = asRecord(settingsValue(body));
  if (value === null) return { routing: null, fallbacks: null, pools: null };
  return {
    routing: normalizeEntries(value["routing"]),
    fallbacks: normalizeFallbacks(value["fallbacks"]),
    pools: normalizeEntries(value["pools"]),
  };
}

/** True when the Gateway reported at least one of the three providers keys. */
export function providerSettingsReported(settings: ProviderSettings): boolean {
  return settings.routing !== null || settings.fallbacks !== null || settings.pools !== null;
}

/**
 * The read-only account list: pool entries first, then routing entries the
 * pools did not already name. Status is only ever a server field.
 */
export function providerAccounts(settings: ProviderSettings): ProviderAccount[] {
  const accounts: ProviderAccount[] = [];
  const seen = new Set<string>();
  for (const source of [settings.pools, settings.routing]) {
    if (source === null) continue;
    for (const entry of source) {
      const id = entry.id || "(unnamed entry)";
      if (seen.has(id)) continue;
      seen.add(id);
      accounts.push({ id, status: entryStatus(entry.raw) });
    }
  }
  return accounts;
}

export function providerSettingsDraft(settings: ProviderSettings): ProviderSettingsDraft {
  return {
    routing: settings.routing === null ? null : settings.routing.map((entry) => ({ ...entry })),
    fallbacks: settings.fallbacks === null ? null : [...settings.fallbacks],
    pools: settings.pools === null ? null : settings.pools.map((entry) => ({ ...entry })),
  };
}

/**
 * Only fields the draft actually knows are sent. A field the Gateway did not
 * report (null) is omitted rather than sent as `[]`/`{}` — sending an empty
 * value would erase a stored setting the operator never saw.
 */
export function providerSettingsPayload(draft: ProviderSettingsDraft): ProviderSettingsPayload {
  const payload: ProviderSettingsPayload = {};
  if (draft.routing !== null) payload.routing = draft.routing.map((entry) => sanitizedRecord(entry.raw));
  if (draft.fallbacks !== null) payload.fallbacks = [...draft.fallbacks];
  if (draft.pools !== null) payload.pools = draft.pools.map((entry) => sanitizedRecord(entry.raw));
  return payload;
}

export function providerSettingsEqual(a: ProviderSettingsDraft, b: ProviderSettingsDraft): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/* ── Ordering helpers (pure, shared by both list editors) ────────────────── */

/** Swap one item with its neighbour; out-of-range moves return an unchanged copy. */
export function moveEntry<T>(items: readonly T[], index: number, delta: number): T[] {
  const next = [...items];
  const target = index + delta;
  if (index < 0 || index >= next.length || target < 0 || target >= next.length) return next;
  const moved = next[index];
  const displaced = next[target];
  if (moved === undefined || displaced === undefined) return next;
  next[index] = displaced;
  next[target] = moved;
  return next;
}

export function removeAt<T>(items: readonly T[], index: number): T[] {
  return items.filter((_, i) => i !== index);
}

/** Append a provider id once; empty and duplicate ids are refused. */
export function addProviderId(entries: readonly ProviderEntry[], id: string): ProviderEntry[] {
  const trimmed = id.trim();
  if (!trimmed || entries.some((entry) => entry.id === trimmed)) return [...entries];
  return [...entries, { id: trimmed, raw: { provider: trimmed } }];
}

export function addUniqueString(items: readonly string[], value: string): string[] {
  const trimmed = value.trim();
  if (!trimmed || items.includes(trimmed)) return [...items];
  return [...items, trimmed];
}

/* ── Safety & approvals ─────────────────────────────────────────────────── */

export interface GuardrailEntry {
  /**
   * React mount identity for the editable row, minted when the row is created
   * and never derived from the text (a value key would remount the input on
   * every keystroke). Not part of the payload.
   */
  id: string;
  key: string;
  /** The server's original value, preserved while the text is untouched. */
  original: unknown;
  /** The editable text form. */
  text: string;
}

let nextGuardrailRowId = 1;

/** Mint a guardrail row id. Unique per session; never reused. */
export function newGuardrailRowId(): string {
  return `guardrail-${nextGuardrailRowId++}`;
}

export interface SafetySettings {
  approval_mode: string | null;
  guardrails: GuardrailEntry[] | null;
}

export interface SafetySettingsDraft {
  approval_mode: string | null;
  guardrails: GuardrailEntry[] | null;
}

export interface SafetySettingsPayload {
  approval_mode?: string;
  guardrails?: Record<string, unknown>;
}

function guardrailText(value: unknown): string {
  if (typeof value === "string") return value;
  if (value === undefined) return "";
  if (value === null) return "null";
  if (
    typeof value === "number" ||
    typeof value === "boolean" ||
    typeof value === "bigint" ||
    typeof value === "symbol"
  ) {
    return String(value);
  }
  try {
    const json = JSON.stringify(value);
    return json ?? "[unserializable]";
  } catch {
    return "[unserializable]";
  }
}

/**
 * Read an edited value back. JSON scalars/containers are honoured; anything
 * else stays the literal string the operator typed.
 */
function parseGuardrailValue(text: string): unknown {
  const trimmed = text.trim();
  if (trimmed === "true") return true;
  if (trimmed === "false") return false;
  if (trimmed === "null") return null;
  if (trimmed !== "" && Number.isFinite(Number(trimmed))) return Number(trimmed);
  if ((trimmed.startsWith("{") && trimmed.endsWith("}")) || (trimmed.startsWith("[") && trimmed.endsWith("]"))) {
    try {
      return JSON.parse(trimmed);
    } catch {
      return text;
    }
  }
  return text;
}

function normalizeGuardrails(value: unknown): GuardrailEntry[] | null {
  const rec = asRecord(value);
  if (rec === null) return null;
  return Object.entries(rec).map(([key, entry]) => ({
    id: newGuardrailRowId(),
    key,
    original: entry,
    text: guardrailText(entry),
  }));
}

export function normalizeSafetySettings(body: unknown): SafetySettings {
  const value = asRecord(settingsValue(body));
  if (value === null) return { approval_mode: null, guardrails: null };
  const mode = value["approval_mode"];
  return {
    // Verbatim: an unknown mode is a real server answer, not something to
    // snap to "smart" or "off".
    approval_mode: typeof mode === "string" && mode.trim() ? mode : null,
    guardrails: normalizeGuardrails(value["guardrails"]),
  };
}

export function safetySettingsDraft(settings: SafetySettings): SafetySettingsDraft {
  return {
    approval_mode: settings.approval_mode,
    guardrails:
      settings.guardrails === null
        ? null
        : settings.guardrails.map((entry) => ({ ...entry })),
  };
}

export function guardrailsToObject(entries: readonly GuardrailEntry[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const entry of entries) {
    const key = entry.key.trim();
    if (!key) continue;
    out[key] = entry.text === guardrailText(entry.original) ? entry.original : parseGuardrailValue(entry.text);
  }
  return out;
}

/** Omit a field the Gateway never reported; never send a default in its place. */
export function safetyPayload(draft: SafetySettingsDraft): SafetySettingsPayload {
  const payload: SafetySettingsPayload = {};
  if (draft.approval_mode !== null) payload.approval_mode = draft.approval_mode;
  if (draft.guardrails !== null) payload.guardrails = guardrailsToObject(draft.guardrails);
  return payload;
}

export function safetySettingsEqual(a: SafetySettingsDraft, b: SafetySettingsDraft): boolean {
  // Row ids are mount identity, not content: dropped so that re-adding a
  // removed guardrail with the same key/value does not read as "unsaved".
  const content = (draft: SafetySettingsDraft) =>
    JSON.stringify({
      approval_mode: draft.approval_mode,
      guardrails:
        draft.guardrails?.map(({ key, original, text }) => ({ key, original, text })) ?? null,
    });
  return content(a) === content(b);
}

/* ── Transport ──────────────────────────────────────────────────────────── */

const providerPath = (name: string) => `/bots/${encodeURIComponent(name)}/settings/providers`;
const safetyPath = (name: string) => `/bots/${encodeURIComponent(name)}/settings/safety`;

/**
 * PUT rides the shared `send` transport. `lib/http` publishes `get`/`send`
 * (there is no separate `put` export), so the verb is named here once.
 */
function put<T>(path: string, payload: unknown): Promise<T> {
  return send<T>(path, "PUT", { value: payload });
}

export async function fetchBotProviderSettings(name: string): Promise<ProviderSettings> {
  return normalizeProviderSettings(await get<unknown>(providerPath(name)));
}

export async function saveBotProviderSettings(
  name: string,
  payload: ProviderSettingsPayload,
): Promise<ProviderSettings> {
  return normalizeProviderSettings(await put<unknown>(providerPath(name), payload));
}

export async function fetchBotSafetySettings(name: string): Promise<SafetySettings> {
  return normalizeSafetySettings(await get<unknown>(safetyPath(name)));
}

export async function saveBotSafetySettings(name: string, payload: SafetySettingsPayload): Promise<SafetySettings> {
  return normalizeSafetySettings(await put<unknown>(safetyPath(name), payload));
}
