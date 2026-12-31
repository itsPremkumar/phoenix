/**
 * One place for the "which key did the server put the rows under?" question.
 *
 * Every feature client used to re-implement `asList(body, ["data", ...])` with
 * a slightly different key list. When a Rust handler changed its envelope
 * from `{goals:[...]}` to `{data:[...]}` the panel silently rendered empty.
 * These helpers accept BOTH shapes (and a bare array), so a contract change
 * can never make a section claim "no data" when the server answered data.
 */

export type Row = Record<string, unknown>;
export type Rec = Row;

export function asRecord(value: unknown): Row | null {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Row) : null;
}

/** Return an empty record when a payload is absent or has the wrong shape. */
export function asRecordOrEmpty(value: unknown): Row {
  return asRecord(value) ?? {};
}

/** First key whose value is present and not null. */
export function first<T = unknown>(row: unknown, keys: readonly string[]): T | undefined {
  const rec = asRecord(row);
  if (!rec) return undefined;
  for (const key of keys) {
    const value = rec[key];
    if (value !== undefined && value !== null) return value as T;
  }
  return undefined;
}

export function firstString(row: unknown, keys: readonly string[], fallback = ""): string {
  const value = first<unknown>(row, keys);
  return typeof value === "string" ? value : fallback;
}

export function firstNumber(row: unknown, keys: readonly string[], fallback = 0): number {
  const value = first<unknown>(row, keys);
  const n = typeof value === "number" ? value : Number(value);
  return Number.isFinite(n) ? n : fallback;
}

export function firstBool(row: unknown, keys: readonly string[], fallback = false): boolean {
  const value = first<unknown>(row, keys);
  return typeof value === "boolean" ? value : fallback;
}

/**
 * Get an array of rows from any common envelope:
 *   [{...}] | {data:[...]} | {goals:[...]} | {links:[...]} | {items:[...]}
 */
export function rows(body: unknown, keys: readonly string[] = []): Row[] {
  if (Array.isArray(body)) return body.filter(isRow);
  const rec = asRecord(body);
  if (!rec) return [];
  for (const key of keys) {
    const value = rec[key];
    if (Array.isArray(value)) return value.filter(isRow);
  }
  // Generic envelopes used by the Rust API.
  for (const key of ["data", "items", "results", "rows", "records"] as const) {
    const value = rec[key];
    if (Array.isArray(value)) return value.filter(isRow);
  }
  return [];
}

function isRow(value: unknown): value is Row {
  return value !== null && typeof value === "object";
}

/** Unwrap a single entity from `{thing: {...}}` or a bare object. */
export function entity(body: unknown, keys: readonly string[] = []): Row | null {
  const rec = asRecord(body);
  if (!rec) return null;
  for (const key of keys) {
    const value = rec[key];
    if (isRow(value)) return value;
  }
  return rec;
}

/** Count from `{count}`, `{total}`, or the length of the first array. */
export function count(body: unknown, keys: readonly string[] = ["count", "total"]): number {
  const rec = asRecord(body);
  if (!rec) return Array.isArray(body) ? body.length : 0;
  const n = first<unknown>(rec, keys);
  if (typeof n === "number") return n;
  const list = rows(rec);
  return list.length;
}

/**
 * Canonical nullable scalar readers.
 *
 * Feature clients historically declared their own `optStr`/`optNum`/etc.
 * with slightly different null handling. These are the reusable canonical
 * versions — the strict default is unchanged, and the two historical
 * divergences opt into `coerce` explicitly:
 *
 *   - `integration.ts` painted `""` for every non-string (use `fallback: ""`);
 *   - `systemMonitor.ts` read numeric strings via `Number(v)` (use `coerce`).
 *
 * A coercion never invents a value for `null`/`undefined`: those still resolve
 * to the caller's fallback (`null` by default), so "not reported" stays
 * distinguishable from a real zero or empty string.
 */
export interface OptScalarOptions<TFallback = null> {
  /** Convert a non-matching, non-null primitive instead of returning null. */
  coerce?: boolean;
  /** Value used when the field is absent or unreadable. Defaults to `null`. */
  fallback?: TFallback;
}

export function optStr(value: unknown): string | null;
export function optStr(value: unknown, options: OptScalarOptions<""> & { fallback: "" }): string;
export function optStr(value: unknown, options?: OptScalarOptions<string | null>): string | null {
  if (typeof value === "string") return value;
  if (options?.coerce) {
    const coerced = text(value, "");
    if (coerced !== "") return coerced;
  }
  return options?.fallback ?? null;
}

/**
 * A display string from an unknown scalar: strings pass through, the other
 * stringifiable primitives are converted, and everything else (objects,
 * arrays, symbols, null, undefined) yields `fallback`.
 *
 * This is `String(value)` without the "[object Object]" trap the
 * `no-base-to-string` lint exists to catch.
 */
export function text(value: unknown, fallback = ""): string {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean" || typeof value === "bigint")
    return String(value);
  return fallback;
}

export function optNum(value: unknown): number | null;
export function optNum(value: unknown, options: OptScalarOptions): number | null;
export function optNum(value: unknown, options?: OptScalarOptions): number | null {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (value !== null && value !== undefined && options?.coerce) {
    const n = Number(value);
    return Number.isFinite(n) ? n : null;
  }
  return options?.fallback ?? null;
}

export function optBool(value: unknown): boolean | null {
  return typeof value === "boolean" ? value : null;
}

/** A string list, or `null` when the value is not an array. */
export function optStrList(value: unknown): string[] | null {
  return Array.isArray(value)
    ? value.filter((entry): entry is string => typeof entry === "string")
    : null;
}

export function record(value: unknown): Row | null {
  return asRecord(value);
}

/**
 * A nested object, or `{}` — unlike `record`/`asRecord` above, which return
 * `null`, callers of this reader index the result directly without a guard.
 * (phoenix/transform.ts keeps its own `{}`-returning `record` for the same
 * reason; the two defaults must not be conflated.)
 */
export function objectOr(value: unknown): Record<string, unknown> {
  return asRecord(value) ?? {};
}

/** A finite non-negative count, or `null` for "not reported". `0` is preserved. */
export function measuredCount(value: unknown): number | null {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) return null;
  return value;
}

/**
 * A counter table, or `null`. Strict: the key was absent, it was not a
 * record, or at least one value was not a finite number — any of those is
 * unreadable rather than a partial table, so it never degrades to `{}` or
 * drops the bad entry the way `countMap` does.
 */
export function optCounts(value: unknown): Record<string, number> | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const entries: Array<[string, number]> = [];
  for (const [key, entry] of Object.entries(value as Row)) {
    if (typeof entry !== "number" || !Number.isFinite(entry)) return null;
    entries.push([key, entry]);
  }
  // Object.fromEntries defines own data properties (what JSON.parse does), so
  // a server key literally named `__proto__` becomes a normal entry instead of
  // hitting the prototype setter - `out[key] = entry` would silently drop it
  // and, for an object value, mutate the result's prototype.
  return Object.fromEntries(entries);
}

export function countMap(value: unknown): Record<string, number> {
  const rec = asRecord(value);
  if (!rec) return {};
  // Same reason as optCounts: never assign through `out[key] =`.
  return Object.fromEntries(
    Object.entries(rec).filter(
      (entry): entry is [string, number] =>
        typeof entry[1] === "number" && Number.isFinite(entry[1]),
    ),
  );
}

/** Compatibility aliases for the nullable scalar readers above. */
export { optNum as numOrNull, optStr as strOrNull };
