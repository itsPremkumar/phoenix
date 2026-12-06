/**
 * Runtime configuration admin surface.
 *
 * Routes (the Gateway mounts them under `/api`):
 *
 *   GET    /admin/config                    -> { sections: { <id>: { value, version, source, updated_at } } }
 *   PUT    /admin/config/{section}          -> { value, expected_version? } -> the same entry shape
 *   GET    /admin/providers/{id}/keys       -> { keys: [{ ref, status, added_at }] }
 *   POST   /admin/providers/{id}/keys       -> { key } -> { ref, status }
 *   DELETE /admin/providers/{id}/keys/{ref} -> { removed: true }
 *   POST   /admin/config/reload            -> { applied, version }
 *
 * The server REDACTES section values and never returns a provider key value.
 * This client keeps that promise on both ends:
 *
 *   - **Nothing secret is displayed.** Section values pass through a recursive
 *     sanitiser on read, and provider-key rows are reduced to ref/status/
 *     added_at, so an echoed `key` field never reaches the UI.
 *   - **Nothing secret is sent back.** Every write payload is sanitised again,
 *     so a key-shaped field cannot round-trip even if a broken server echoed one.
 *   - **A new provider key is write-only.** It is accepted as an argument, sent
 *     once, and never copied into the parsed receipt.
 *
 * The parsers are deliberately tolerant about envelopes (`{sections: ...}` or a
 * bare map, `{keys: [...]}` or a bare array) and about entry shapes (numeric
 * strings for versions, a status object instead of a string), because the
 * backend lane may settle on either spelling. Absence is preserved as `null` /
 * `hasValue: false` - never defaulted to `{}`, `0`, `"active"` or `false`; a
 * Gateway that did not report a field must not read as one that chose a value.
 */

import { asRecord, firstString, optNum, optStr } from "./api-envelope";
import { errMsg, get, send } from "./http";

/* ── Section catalogue ──────────────────────────────────────────────────── */

export interface RuntimeSectionDefinition {
  id: string;
  label: string;
  hint: string;
}

/** Display order and plain-language purpose of the known sections. */
export const RUNTIME_CONFIG_SECTIONS: readonly RuntimeSectionDefinition[] = [
  {
    id: "model_catalog",
    label: "Model catalog",
    hint: "Models, providers and pricing the Gateway serves.",
  },
  {
    id: "operator_selections",
    label: "Operator selections",
    hint: "The default model and other operator-level choices.",
  },
  {
    id: "plugin_enablement",
    label: "Plugins",
    hint: "Which plugins are enabled and how they load.",
  },
  {
    id: "workspace_settings",
    label: "Workspace",
    hint: "Server, scheduler, database-client and workspace behaviour.",
  },
  {
    id: "security",
    label: "Security",
    hint: "CORS, tokens, query limits and redaction policy.",
  },
  {
    id: "limits",
    label: "Limits",
    hint: "Timeouts, body sizes and other request bounds.",
  },
];

export function runtimeSectionLabel(id: string): string {
  return RUNTIME_CONFIG_SECTIONS.find((definition) => definition.id === id)?.label ?? id;
}

/* ── Secret hygiene ─────────────────────────────────────────────────────── */

/**
 * Field names that carry a credential. `key_env`, `key_id` and `key_name` are
 * deliberately exempt: they name where a key lives, they are not the key.
 * The policy is the one `bot-access-settings.ts` publishes.
 */
export function isSecretFieldName(name: string): boolean {
  const normalized = name.toLowerCase();
  if (normalized === "key_env" || normalized === "key_id" || normalized === "key_name") return false;
  return (
    normalized === "key" ||
    normalized === "auth" ||
    /(^|_)(api_?key|secret|token|password|passwd|credential|credentials|authorization|bearer)($|_)/.test(
      normalized,
    )
  );
}

/** A value that looks like a raw provider key, whatever field it hides in. */
const RAW_KEY_VALUE =
  /^(?:sk|pk|rk|ak)-[A-Za-z0-9_-]{8,}$|^xox[abp]-[A-Za-z0-9-]{8,}$|^gh[pousr]_[A-Za-z0-9]{8,}$|^glpat-[A-Za-z0-9_-]{8,}$/;

function looksLikeRawKey(value: string): boolean {
  return RAW_KEY_VALUE.test(value.trim());
}

/**
 * Recursively drop credential-shaped fields and raw-key-shaped strings.
 *
 * Depth is bounded: a config section is a small document, and an adversarial
 * cyclic payload is not worth a stack overflow.
 */
export function sanitizeConfigValue(value: unknown, depth = 0): unknown {
  if (depth > 6) return undefined;
  if (Array.isArray(value)) {
    return value
      .map((item) => sanitizeConfigValue(item, depth + 1))
      .filter((item) => item !== undefined);
  }
  const record = asRecord(value);
  if (record === null) {
    if (typeof value === "string" && looksLikeRawKey(value)) return undefined;
    return value;
  }
  const out: Record<string, unknown> = {};
  for (const [key, entry] of Object.entries(record)) {
    if (isSecretFieldName(key)) continue;
    const clean = sanitizeConfigValue(entry, depth + 1);
    if (clean !== undefined) out[key] = clean;
  }
  return out;
}

/* ── Section entries ────────────────────────────────────────────────────── */

export interface RuntimeConfigEntry {
  section: string;
  /** True when the Gateway reported this section at all. */
  reported: boolean;
  /** True when the entry carried a `value` field (or was a bare value). */
  hasValue: boolean;
  /** Sanitized value; undefined when the entry did not carry one. */
  value: unknown;
  version: number | null;
  source: string | null;
  updatedAt: string | null;
}

export interface RuntimeConfig {
  sections: RuntimeConfigEntry[];
}

export interface RuntimeSectionRow {
  id: string;
  label: string;
  /** null = the Gateway did not report this section. */
  entry: RuntimeConfigEntry | null;
}

function sourceText(value: unknown): string | null {
  if (typeof value === "string" && value.trim()) return value;
  const record = asRecord(value);
  if (record === null) return null;
  const named = firstString(record, ["kind", "name", "origin", "source", "path"]);
  if (named) return named;
  try {
    const json = JSON.stringify(sanitizeConfigValue(record));
    return json && json !== "{}" ? json : null;
  } catch {
    return null;
  }
}

function updatedAtText(value: unknown): string | null {
  if (typeof value === "string" && value.trim()) return value;
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  return null;
}

/** One section entry, from the entry shape or a bare value. */
export function normalizeRuntimeConfigEntry(section: string, raw: unknown): RuntimeConfigEntry {
  const record = asRecord(raw);
  if (record === null) {
    const present = raw !== undefined && raw !== null;
    return {
      section,
      reported: raw !== undefined,
      hasValue: present,
      value: present ? sanitizeConfigValue(raw) : undefined,
      version: null,
      source: null,
      updatedAt: null,
    };
  }
  const hasValueField = "value" in record;
  const looksLikeEntry =
    hasValueField ||
    "version" in record ||
    "source" in record ||
    "origin" in record ||
    "updated_at" in record ||
    "updatedAt" in record;
  return {
    section,
    reported: true,
    hasValue: hasValueField || !looksLikeEntry,
    value: hasValueField
      ? sanitizeConfigValue(record.value)
      : looksLikeEntry
        ? undefined
        : sanitizeConfigValue(record),
    version: optNum(record.version, { coerce: true }),
    source: sourceText(record.source ?? record.origin),
    updatedAt: updatedAtText(record.updated_at ?? record.updatedAt),
  };
}

const SECTION_META_KEYS = new Set([
  "sections",
  "data",
  "version",
  "source",
  "origin",
  "updated_at",
  "updatedAt",
  "applied",
]);

export function normalizeRuntimeConfig(body: unknown): RuntimeConfig {
  const root = asRecord(body);
  const nested = root === null ? null : asRecord(root.data);
  const enveloped = root === null ? null : asRecord(root.sections);
  const nestedSections = nested === null ? null : asRecord(nested.sections);
  const sections = enveloped ?? nestedSections ?? root ?? {};
  const directMap = enveloped === null && nestedSections === null;

  const entries: RuntimeConfigEntry[] = [];
  for (const [section, raw] of Object.entries(sections)) {
    // A bare map may also carry top-level metadata; it is not a section.
    if (directMap && SECTION_META_KEYS.has(section)) continue;
    entries.push(normalizeRuntimeConfigEntry(section, raw));
  }
  return { sections: entries };
}

export function runtimeSection(config: RuntimeConfig, section: string): RuntimeConfigEntry | null {
  return config.sections.find((entry) => entry.section === section) ?? null;
}

/**
 * Canonical sections first (reported or not), then any extra section the
 * Gateway reported, in server order.
 */
export function runtimeSectionRows(config: RuntimeConfig): RuntimeSectionRow[] {
  const byId = new Map(config.sections.map((entry) => [entry.section, entry]));
  const rows: RuntimeSectionRow[] = RUNTIME_CONFIG_SECTIONS.map((definition) => ({
    id: definition.id,
    label: definition.label,
    entry: byId.get(definition.id) ?? null,
  }));
  const known = new Set(rows.map((row) => row.id));
  for (const entry of config.sections) {
    if (known.has(entry.section)) continue;
    rows.push({ id: entry.section, label: runtimeSectionLabel(entry.section), entry });
  }
  return rows;
}

/* ── Provider keys ─────────────────────────────────────────────────────── */

export interface ProviderKeyRow {
  ref: string;
  status: string | null;
  addedAt: string | null;
}

export interface ProviderKeyReceipt {
  ref: string | null;
  status: string | null;
}

function statusText(value: unknown): string | null {
  if (typeof value === "string" && value.trim()) return value;
  const record = asRecord(value);
  if (record !== null) return firstString(record, ["status", "state", "health"]) || null;
  return null;
}

function addedAtText(value: unknown): string | null {
  if (typeof value === "string" && value.trim()) return value;
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  return null;
}

/** `{keys: [...]}`, `{data: [...]}` or a bare array; only ref/status/added_at survive. */
export function normalizeProviderKeys(body: unknown): ProviderKeyRow[] {
  const root = asRecord(body);
  const list = Array.isArray(body)
    ? body
    : root !== null && Array.isArray(root.keys)
      ? root.keys
      : root !== null && Array.isArray(root.data)
        ? root.data
        : [];
  const rows: ProviderKeyRow[] = [];
  for (const item of list) {
    const record = asRecord(item);
    if (record === null) continue;
    const ref = firstString(record, ["ref", "key_ref", "id", "name"]).trim();
    if (!ref) continue;
    rows.push({
      ref,
      status: statusText(record.status ?? record.state ?? record.health),
      addedAt: addedAtText(record.added_at ?? record.addedAt ?? record.created_at),
    });
  }
  return rows;
}

/** The POST receipt: ref/status only - a key the server echoes is never read. */
export function normalizeProviderKeyReceipt(body: unknown): ProviderKeyReceipt {
  const record = asRecord(body);
  if (record === null) return { ref: null, status: null };
  return {
    ref: optStr(record.ref ?? record.key_ref ?? record.id),
    status: statusText(record.status ?? record.state),
  };
}

export function providerKeyStatusLabel(status: string | null): string {
  return status ?? "not reported";
}

export type KeyStatusTone = "green" | "amber" | "red" | "gray";

export function providerKeyStatusTone(status: string | null): KeyStatusTone {
  if (status === null) return "gray";
  const normalized = status.toLowerCase();
  // Red first: "invalid" contains "valid", so the positive check must not win.
  if (/(invalid|revoked|error|fail|expired|disabled)/.test(normalized)) return "red";
  if (/(cool|rate|throttl|warn|pending|staged)/.test(normalized)) return "amber";
  if (/(active|ready|ok|valid|healthy)/.test(normalized)) return "green";
  return "gray";
}

/* ── Reload / delete results ────────────────────────────────────────────── */

export interface RuntimeConfigReload {
  /** null = the Gateway did not report whether the reload applied. */
  applied: boolean | null;
  version: number | null;
}

export function normalizeReloadResult(body: unknown): RuntimeConfigReload {
  const record = asRecord(body);
  return {
    applied: record !== null && typeof record.applied === "boolean" ? record.applied : null,
    version: optNum(record?.version, { coerce: true }),
  };
}

/** `{removed: true}`; null = the Gateway did not report a verdict. */
export function normalizeRemoved(body: unknown): boolean | null {
  const record = asRecord(body);
  return record !== null && typeof record.removed === "boolean" ? record.removed : null;
}

/* ── JSON editor helpers ───────────────────────────────────────────────── */

export function configEditorText(value: unknown): string {
  try {
    const json = JSON.stringify(value, null, 2);
    return json === undefined ? "" : json;
  } catch {
    return "";
  }
}

export type ConfigEditorParse =
  | { ok: true; value: unknown }
  | { ok: false; error: string };

export function parseConfigEditorText(text: string): ConfigEditorParse {
  try {
    return { ok: true, value: JSON.parse(text) };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? error.message : "Invalid JSON" };
  }
}

/** Order-independent rendering, so a reordered object is not "dirty". */
function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonical).join(",")}]`;
  const record = asRecord(value);
  if (record !== null) {
    return `{${Object.keys(record)
      .sort()
      .map((key) => `${JSON.stringify(key)}:${canonical(record[key])}`)
      .join(",")}}`;
  }
  const json = JSON.stringify(value);
  return json === undefined ? String(value) : json;
}

export function configValuesEqual(a: unknown, b: unknown): boolean {
  return canonical(a) === canonical(b);
}

/* ── Failure text ───────────────────────────────────────────────────────── */

function errorStatus(error: unknown): number | null {
  const status = (error as { status?: unknown } | null | undefined)?.status;
  return typeof status === "number" ? status : null;
}

export function isStaleConflict(error: unknown): boolean {
  return errorStatus(error) === 409;
}

/**
 * A 409 is not a validation failure: the value may be perfectly valid and the
 * operator's copy is simply stale. Say that, and say what to do about it.
 */
export function configSaveFailure(error: unknown): string {
  const status = errorStatus(error);
  if (status === 409) {
    return "Conflict: this section changed on the server since it was loaded. Reload from disk, re-apply your change and save again.";
  }
  if (status === 400) return `The Gateway rejected this value: ${errMsg(error)}`;
  return errMsg(error);
}

/* ── Transport ─────────────────────────────────────────────────────────── */

const ADMIN_CONFIG = "/admin/config";

function providerKeysPath(providerId: string): string {
  return `/admin/providers/${encodeURIComponent(providerId)}/keys`;
}

function entryFromResponse(section: string, body: unknown): RuntimeConfigEntry {
  const record = asRecord(body);
  if (record !== null) {
    const sections = asRecord(record.sections);
    if (sections !== null && sections[section] !== undefined) {
      return normalizeRuntimeConfigEntry(section, sections[section]);
    }
  }
  return normalizeRuntimeConfigEntry(section, body);
}

export async function fetchRuntimeConfig(): Promise<RuntimeConfig> {
  return normalizeRuntimeConfig(await get<unknown>(ADMIN_CONFIG));
}

export async function saveRuntimeConfigSection(
  section: string,
  value: unknown,
  expectedVersion?: number | null,
): Promise<RuntimeConfigEntry> {
  const payload: { value: unknown; expected_version?: number } = {
    value: sanitizeConfigValue(value),
  };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    payload.expected_version = expectedVersion;
  }
  const body = await send<unknown>(`${ADMIN_CONFIG}/${encodeURIComponent(section)}`, "PUT", payload);
  return entryFromResponse(section, body);
}

export async function listProviderKeys(providerId: string): Promise<ProviderKeyRow[]> {
  return normalizeProviderKeys(await get<unknown>(providerKeysPath(providerId)));
}

/**
 * Add a provider key. The key is write-only: it is sent once and the parsed
 * receipt carries only ref/status, never the value.
 */
export async function addProviderKey(providerId: string, key: string): Promise<ProviderKeyReceipt> {
  const body = await send<unknown>(providerKeysPath(providerId), "POST", { key });
  return normalizeProviderKeyReceipt(body);
}

export async function deleteProviderKey(providerId: string, ref: string): Promise<boolean | null> {
  const body = await send<unknown>(
    `${providerKeysPath(providerId)}/${encodeURIComponent(ref)}`,
    "DELETE",
  );
  return normalizeRemoved(body);
}

export async function reloadRuntimeConfig(): Promise<RuntimeConfigReload> {
  return normalizeReloadResult(await send<unknown>(`${ADMIN_CONFIG}/reload`, "POST"));
}
