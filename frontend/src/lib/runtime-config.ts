/**
 * Runtime configuration admin surface.
 *
 * Routes (the Gateway mounts them under `/api`):
 *
 *   GET    /admin/config                    -> { sections: [{ section, value, version, source, updated_at }], count }
 *                                             (older documents: a map keyed by section id)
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
 *     so a key-shaped field cannot round-trip even if a broken server echoed
 *     one. A `[REDACTED]` placeholder is the one exception: it is not a
 *     secret, and the server restores the stored value it stands for instead
 *     of the save overwriting it.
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

interface RuntimeSectionDefinition {
  id: string;
  label: string;
  hint: string;
}

/**
 * Display order and plain-language purpose of the known sections.
 *
 * This is the Gateway's real catalog (`phoenix_config::runtime_config::Section::ALL`):
 * a section not listed here is not accepted by `PUT /admin/config/{section}`.
 * `security` and `limits` are not runtime-config sections; they are
 * subsections of the boot `Config` and have no stored row.
 */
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
];

function runtimeSectionLabel(id: string): string {
  return RUNTIME_CONFIG_SECTIONS.find((definition) => definition.id === id)?.label ?? id;
}

/* ── Secret hygiene ─────────────────────────────────────────────────────── */

/** What a redacted value looks like on the wire (`REDACTED_SECRET` in Rust). */
const REDACTED_PLACEHOLDER = "[REDACTED]";

/** Components that always name a credential, wherever they appear. */
const SECRET_COMPONENTS = new Set([
  "secret",
  "password",
  "passwd",
  "credential",
  "credentials",
  "authorization",
  "bearer",
  "apikey",
]);

/** Components that qualify a `key`/`keys` component as a credential. */
const KEY_QUALIFIERS = new Set(["api", "private", "access", "signing", "encryption", "master", "auth"]);

/**
 * Split a field name into lower-case components: camelCase becomes
 * `camel_case`, `-` becomes `_`, empty segments are dropped.
 */
function fieldComponents(name: string): string[] {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .toLowerCase()
    .replace(/-/g, "_")
    .split("_")
    .filter((component) => component.length > 0);
}

/**
 * Field names that carry a credential.
 *
 * The same rule as `is_secret_key` in `phoenix-storage-contracts`
 * (`runtime_config_repository.rs`), so a value this client keeps is a value
 * the server keeps:
 *
 * - `secret`, `password`, `passwd`, `credential(s)`, `authorization`,
 *   `bearer` or `apikey` as a component marks a credential anywhere;
 * - `token` marks one only as the LAST component (`token`, `access_token`,
 *   `refresh_token`) - `max_tokens`, `token_budget`, `tokenizer` and
 *   `token_count` are measurements, not credentials;
 * - `key` marks one when it is the whole name or paired with `api`,
 *   `private`, `access`, `signing`, `encryption`, `master` or `auth`;
 * - a name whose last component is `env`, `id` or `name` points at a
 *   credential (`key_env`, `api_key_env`, `token_id`); it is not one.
 */
export function isSecretFieldName(name: string): boolean {
  const components = fieldComponents(name);
  const last = components[components.length - 1];
  if (!last) return false;
  if (last === "env" || last === "id" || last === "name") return false;
  if (components.some((component) => SECRET_COMPONENTS.has(component))) return true;
  if (components.some((component, index) => component === "api" && components[index + 1] === "key")) {
    return true;
  }
  if (last === "token") return true;
  if (
    (last === "key" || last === "keys") &&
    components.slice(0, -1).some((component) => KEY_QUALIFIERS.has(component))
  ) {
    return true;
  }
  return components.length === 1 && components[0] === "key";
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
    if (isSecretFieldName(key)) {
      // A placeholder is not a secret: keep it so the server can restore the
      // stored value instead of the save erasing it. Anything else under a
      // credential-shaped name is dropped and never sent.
      if (entry === REDACTED_PLACEHOLDER) out[key] = entry;
      continue;
    }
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
  /** Whether a write is live; null = the Gateway did not report it. */
  applied: boolean | null;
  /** The Gateway's own note about the write, verbatim. */
  note: string | null;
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
function normalizeRuntimeConfigEntry(section: string, raw: unknown): RuntimeConfigEntry {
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
      applied: null,
      note: null,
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
      ? sanitizeConfigValue(record["value"])
      : looksLikeEntry
        ? undefined
        : sanitizeConfigValue(record),
    version: optNum(record["version"], { coerce: true }),
    source: sourceText(record["source"] ?? record["origin"]),
    updatedAt: updatedAtText(record["updated_at"] ?? record["updatedAt"]),
    applied: typeof record["applied"] === "boolean" ? record["applied"] : null,
    note: optStr(record["note"]),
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
  // GET /admin/config answers `sections` as an ARRAY of rows
  // (`{section, value, version, source, updated_at}` plus a `count`), while the
  // PUT echo and older documents use a MAP keyed by section id. Both are read.
  if (root !== null && Array.isArray(root["sections"])) {
    const entries: RuntimeConfigEntry[] = [];
    for (const raw of root["sections"]) {
      const record = asRecord(raw);
      if (record === null) continue;
      const id = firstString(record, ["section", "id", "name"]).trim();
      if (!id) continue;
      entries.push(normalizeRuntimeConfigEntry(id, record));
    }
    return { sections: entries };
  }
  const nested = root === null ? null : asRecord(root["data"]);
  const enveloped = root === null ? null : asRecord(root["sections"]);
  const nestedSections = nested === null ? null : asRecord(nested["sections"]);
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

/* ── UI defaults ───────────────────────────────────────────────────────── */

/**
 * `[ui]` workspace defaults and their per-user overrides.
 *
 * The workspace document carries (snake_case on the wire):
 *
 *   [ui]
 *   theme_id = "dark"
 *   locale = "en-US"
 *   page_size = 50
 *   [ui.pagination]
 *   default_page_size = 50
 *   max_page_size = 200
 *   [ui.refresh]
 *   list_refresh_ms = 5000
 *   poll_backoff_base_ms = 1000
 *   poll_backoff_max_ms = 30000
 *
 * Only theme, locale and page size have per-user overrides (the preference
 * namespaces `ui.theme`, `ui.locale` and `ui.page_size`). Resolution reports
 * the source of every effective field - override, workspace default or the
 * built-in fallback - so a surface never presents a fallback as a choice the
 * operator made. Absence stays `null`: a field the document did not carry is
 * never invented as a default here.
 */

export const UI_THEME_IDS = ["light", "dark", "system"] as const;
type UiThemeId = (typeof UI_THEME_IDS)[number];

/** Bounds from the runtime-configuration spec (RC-WS-04). */
export const UI_PAGE_SIZE_MIN = 1;
export const UI_PAGE_SIZE_MAX = 500;
export const UI_REFRESH_MIN_MS = 1000;

interface UiPaginationDefaults {
  defaultPageSize: number | null;
  maxPageSize: number | null;
}

interface UiRefreshDefaults {
  listRefreshMs: number | null;
  pollBackoffBaseMs: number | null;
  pollBackoffMaxMs: number | null;
}

export interface UiDefaults {
  themeId: string | null;
  locale: string | null;
  pageSize: number | null;
  pagination: UiPaginationDefaults;
  refresh: UiRefreshDefaults;
}

/** The per-user half: a partial `[ui]` document, every field optional. */
export interface UiOverrides {
  themeId?: string | null;
  locale?: string | null;
  pageSize?: number | null;
}

/** Last-resort values when neither the user nor the workspace chose one. */
const UI_DEFAULTS_FALLBACK: {
  themeId: UiThemeId;
  locale: string;
  pageSize: number;
  pagination: { defaultPageSize: number; maxPageSize: number };
  refresh: { listRefreshMs: number; pollBackoffBaseMs: number; pollBackoffMaxMs: number };
} = {
  themeId: "system",
  locale: "en",
  pageSize: 50,
  pagination: { defaultPageSize: 50, maxPageSize: 200 },
  refresh: { listRefreshMs: 5000, pollBackoffBaseMs: 1000, pollBackoffMaxMs: 30000 },
};

function isKnownThemeId(value: unknown): value is UiThemeId {
  return typeof value === "string" && (UI_THEME_IDS as readonly string[]).includes(value);
}

/** A syntactically valid BCP-47 tag; `Intl.Locale` throws on garbage. */
function isI18nLocale(value: unknown): boolean {
  if (typeof value !== "string" || !value.trim()) return false;
  try {
    new Intl.Locale(value.trim());
    return true;
  } catch {
    return false;
  }
}

function isPageSize(value: unknown): boolean {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= UI_PAGE_SIZE_MIN &&
    value <= UI_PAGE_SIZE_MAX
  );
}

/** The `[ui]` record of a workspace-settings value, or of a bare `[ui]` document. */
function uiDocument(value: unknown): Record<string, unknown> {
  const root = asRecord(value);
  if (root === null) return {};
  return asRecord(root["ui"]) ?? root;
}

function sizeOrNull(value: unknown): number | null {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value === "string" && value.trim()) {
    const n = Number(value);
    return Number.isFinite(n) ? n : null;
  }
  return null;
}

export function normalizeUiDefaults(value: unknown): UiDefaults {
  const ui = uiDocument(value);
  const pagination = asRecord(ui["pagination"]) ?? {};
  const refresh = asRecord(ui["refresh"]) ?? {};
  return {
    themeId: optStr(ui["theme_id"] ?? ui["themeId"] ?? ui["theme"]),
    locale: optStr(ui["locale"]),
    pageSize: sizeOrNull(ui["page_size"] ?? ui["pageSize"]),
    pagination: {
      defaultPageSize: sizeOrNull(pagination["default_page_size"] ?? pagination["defaultPageSize"]),
      maxPageSize: sizeOrNull(pagination["max_page_size"] ?? pagination["maxPageSize"]),
    },
    refresh: {
      listRefreshMs: sizeOrNull(refresh["list_refresh_ms"] ?? refresh["listRefreshMs"]),
      pollBackoffBaseMs: sizeOrNull(refresh["poll_backoff_base_ms"] ?? refresh["pollBackoffBaseMs"]),
      pollBackoffMaxMs: sizeOrNull(refresh["poll_backoff_max_ms"] ?? refresh["pollBackoffMaxMs"]),
    },
  };
}

export interface UiDefaultsProblem {
  field: string;
  message: string;
}

/**
 * Every reason the stored `[ui]` document cannot be applied as written.
 * Unknown theme, invalid locale, page size outside 1..500, default above max,
 * refresh below 1 s and a backoff base above its max are all named; a valid
 * document yields an empty list.
 */
export function uiDefaultsProblems(defaults: UiDefaults): UiDefaultsProblem[] {
  const problems: UiDefaultsProblem[] = [];
  if (defaults.themeId !== null && !isKnownThemeId(defaults.themeId)) {
    problems.push({
      field: "ui.theme_id",
      message: `Unknown theme "${defaults.themeId}"; known themes are ${UI_THEME_IDS.join(", ")}.`,
    });
  }
  if (defaults.locale !== null && !isI18nLocale(defaults.locale)) {
    problems.push({
      field: "ui.locale",
      message: `"${defaults.locale}" is not a valid i18n locale tag.`,
    });
  }
  const pageSizeFields: Array<[string, number | null]> = [
    ["ui.page_size", defaults.pageSize],
    ["ui.pagination.default_page_size", defaults.pagination.defaultPageSize],
    ["ui.pagination.max_page_size", defaults.pagination.maxPageSize],
  ];
  for (const [field, value] of pageSizeFields) {
    if (value !== null && !isPageSize(value)) {
      problems.push({
        field,
        message: `Page size must be an integer in ${UI_PAGE_SIZE_MIN}..${UI_PAGE_SIZE_MAX}, got ${value}.`,
      });
    }
  }
  const { defaultPageSize, maxPageSize } = defaults.pagination;
  if (defaultPageSize !== null && maxPageSize !== null && defaultPageSize > maxPageSize) {
    problems.push({
      field: "ui.pagination",
      message: `The default page size (${defaultPageSize}) must not exceed the maximum (${maxPageSize}).`,
    });
  }
  const refreshFields: Array<[string, number | null]> = [
    ["ui.refresh.list_refresh_ms", defaults.refresh.listRefreshMs],
    ["ui.refresh.poll_backoff_base_ms", defaults.refresh.pollBackoffBaseMs],
    ["ui.refresh.poll_backoff_max_ms", defaults.refresh.pollBackoffMaxMs],
  ];
  for (const [field, value] of refreshFields) {
    if (value !== null && value < UI_REFRESH_MIN_MS) {
      problems.push({
        field,
        message: `Refresh cadence must be at least ${UI_REFRESH_MIN_MS} ms, got ${value}.`,
      });
    }
  }
  const { pollBackoffBaseMs, pollBackoffMaxMs } = defaults.refresh;
  if (pollBackoffBaseMs !== null && pollBackoffMaxMs !== null && pollBackoffBaseMs > pollBackoffMaxMs) {
    problems.push({
      field: "ui.refresh",
      message: `The poll backoff base (${pollBackoffBaseMs} ms) must not exceed its maximum (${pollBackoffMaxMs} ms).`,
    });
  }
  return problems;
}

type UiValueSource = "override" | "default" | "fallback";

interface UiEffective<T> {
  value: T;
  source: UiValueSource;
}

export interface UiEffectiveDefaults {
  themeId: UiEffective<UiThemeId>;
  locale: UiEffective<string>;
  pageSize: UiEffective<number>;
  /** Problems in the stored defaults plus any rejected override. */
  problems: UiDefaultsProblem[];
}

function resolveUiField<T>(
  field: string,
  override: unknown,
  workspaceDefault: unknown,
  fallback: T,
  valid: (value: unknown) => value is T,
  problems: UiDefaultsProblem[],
): UiEffective<T> {
  if (override !== undefined && override !== null) {
    if (valid(override)) return { value: override, source: "override" };
    problems.push({
      field: `override.${field}`,
      message: `The per-user override ${JSON.stringify(override)} is invalid and was ignored.`,
    });
  }
  if (workspaceDefault !== undefined && workspaceDefault !== null && valid(workspaceDefault)) {
    return { value: workspaceDefault, source: "default" };
  }
  return { value: fallback, source: "fallback" };
}

/**
 * The effective defaults for one session: a valid override wins, then a valid
 * workspace default, then the built-in fallback. An invalid theme is rejected
 * exactly like any other invalid value - it never reaches the session.
 */
export function resolveUiDefaults(defaults: UiDefaults, overrides: UiOverrides = {}): UiEffectiveDefaults {
  const problems = uiDefaultsProblems(defaults);
  const maxPageSize = defaults.pagination.maxPageSize;
  const usableMax = maxPageSize !== null && isPageSize(maxPageSize) ? maxPageSize : null;
  const pageSizeFallback =
    usableMax !== null ? Math.min(UI_DEFAULTS_FALLBACK.pageSize, usableMax) : UI_DEFAULTS_FALLBACK.pageSize;
  return {
    themeId: resolveUiField(
      "theme_id",
      overrides.themeId,
      defaults.themeId,
      UI_DEFAULTS_FALLBACK.themeId,
      isKnownThemeId,
      problems,
    ),
    locale: resolveUiField(
      "locale",
      overrides.locale,
      defaults.locale,
      UI_DEFAULTS_FALLBACK.locale,
      (value): value is string => isI18nLocale(value),
      problems,
    ),
    pageSize: resolveUiField(
      "page_size",
      overrides.pageSize,
      defaults.pageSize,
      pageSizeFallback,
      (value): value is number =>
        typeof value === "number" && isPageSize(value) && (usableMax === null || value <= usableMax),
      problems,
    ),
    problems,
  };
}

/** The `[ui]` document to write back, in the wire's snake_case. */
export function uiDefaultsDocument(defaults: UiDefaults): Record<string, unknown> {
  const ui: Record<string, unknown> = {};
  if (defaults.themeId !== null) ui["theme_id"] = defaults.themeId;
  if (defaults.locale !== null) ui["locale"] = defaults.locale;
  if (defaults.pageSize !== null) ui["page_size"] = defaults.pageSize;
  const pagination: Record<string, unknown> = {};
  if (defaults.pagination.defaultPageSize !== null) {
    pagination["default_page_size"] = defaults.pagination.defaultPageSize;
  }
  if (defaults.pagination.maxPageSize !== null) pagination["max_page_size"] = defaults.pagination.maxPageSize;
  if (Object.keys(pagination).length > 0) ui["pagination"] = pagination;
  const refresh: Record<string, unknown> = {};
  if (defaults.refresh.listRefreshMs !== null) refresh["list_refresh_ms"] = defaults.refresh.listRefreshMs;
  if (defaults.refresh.pollBackoffBaseMs !== null) {
    refresh["poll_backoff_base_ms"] = defaults.refresh.pollBackoffBaseMs;
  }
  if (defaults.refresh.pollBackoffMaxMs !== null) {
    refresh["poll_backoff_max_ms"] = defaults.refresh.pollBackoffMaxMs;
  }
  if (Object.keys(refresh).length > 0) ui["refresh"] = refresh;
  return ui;
}

/**
 * Replace only the `[ui]` subtree of a workspace-settings document, keeping
 * every other section. A field the edit cleared is deleted, which is how
 * "unset - use the next fallback" is expressed.
 */
export function mergeUiDefaults(sectionValue: unknown, defaults: UiDefaults): Record<string, unknown> {
  const root = asRecord(sectionValue) ?? {};
  const existingUi = asRecord(root["ui"]) ?? {};
  const nextUi: Record<string, unknown> = { ...existingUi };
  const document = uiDefaultsDocument(defaults);
  for (const key of ["theme_id", "locale", "page_size"]) {
    if (key in document) nextUi[key] = document[key];
    else delete nextUi[key];
  }
  for (const group of ["pagination", "refresh"] as const) {
    const existingGroup = asRecord(nextUi[group]) ?? {};
    const nextGroup: Record<string, unknown> = { ...existingGroup };
    const documentGroup = asRecord(document[group]) ?? {};
    const ownedKeys =
      group === "pagination"
        ? ["default_page_size", "max_page_size"]
        : ["list_refresh_ms", "poll_backoff_base_ms", "poll_backoff_max_ms"];
    for (const key of ownedKeys) {
      if (!(key in documentGroup)) delete nextGroup[key];
    }
    for (const [key, value] of Object.entries(documentGroup)) nextGroup[key] = value;
    if (Object.keys(nextGroup).length > 0) nextUi[group] = nextGroup;
    else delete nextUi[group];
  }
  const next: Record<string, unknown> = { ...root };
  if (Object.keys(nextUi).length > 0) next["ui"] = nextUi;
  else delete next["ui"];
  return next;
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
    : root !== null && Array.isArray(root["keys"])
      ? root["keys"]
      : root !== null && Array.isArray(root["data"])
        ? root["data"]
        : [];
  const rows: ProviderKeyRow[] = [];
  for (const item of list) {
    const record = asRecord(item);
    if (record === null) continue;
    const ref = firstString(record, ["ref", "key_ref", "id", "name"]).trim();
    if (!ref) continue;
    rows.push({
      ref,
      status: statusText(record["status"] ?? record["state"] ?? record["health"]),
      addedAt: addedAtText(record["added_at"] ?? record["addedAt"] ?? record["created_at"]),
    });
  }
  return rows;
}

/** The POST receipt: ref/status only - a key the server echoes is never read. */
function normalizeProviderKeyReceipt(body: unknown): ProviderKeyReceipt {
  const record = asRecord(body);
  if (record === null) return { ref: null, status: null };
  return {
    ref: optStr(record["ref"] ?? record["key_ref"] ?? record["id"]),
    status: statusText(record["status"] ?? record["state"]),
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
  /** The Gateway's own explanation, verbatim; null when it sent none. */
  reason: string | null;
}

function normalizeReloadResult(body: unknown): RuntimeConfigReload {
  const record = asRecord(body);
  return {
    applied: record !== null && typeof record["applied"] === "boolean" ? record["applied"] : null,
    version: optNum(record?.["version"], { coerce: true }),
    reason: record === null ? null : optStr(record["reason"]),
  };
}

/** `{removed: true}`; null = the Gateway did not report a verdict. */
function normalizeRemoved(body: unknown): boolean | null {
  const record = asRecord(body);
  return record !== null && typeof record["removed"] === "boolean" ? record["removed"] : null;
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
    const sections = asRecord(record["sections"]);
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
