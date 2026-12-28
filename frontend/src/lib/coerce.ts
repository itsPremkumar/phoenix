/** Shared value-coercion helpers for API payload mappers.
 *
 * These are intentionally tiny and behavior-preserving: each helper matches the
 * local semantics that the consuming mappers already relied on.
 */

export type Rec = Record<string, unknown>;

/** Coerce an unknown value to a plain-object record (arrays included), or `{}`. */
export function rec(value: unknown): Rec {
  return value && typeof value === "object" ? (value as Rec) : {};
}

/** A finite number, or `fallback` (default 0). */
export function num(value: unknown, fallback = 0): number {
  const n = Number(value);
  return Number.isFinite(n) ? n : fallback;
}

/** A string, or `fallback`. */
export function str(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

/** A non-empty string, or `null`. */
export function strOrNull(value: unknown): string | null {
  return typeof value === "string" && value !== "" ? value : null;
}

export function bool(value: unknown): boolean {
  return Boolean(value);
}

/** `true`/`false`, or `null` when the value is not a boolean. */
export function boolOrNull(value: unknown): boolean | null {
  return typeof value === "boolean" ? value : null;
}

/** A finite number, or `null`. `0` is preserved; absent/invalid is not coerced. */
export function numOrNull(value: unknown): number | null {
  if (typeof value !== "number" || !Number.isFinite(value)) return null;
  return value;
}

/** Read a string field from a record, or `fallback`. */
export function fieldStr(record: Record<string, unknown>, key: string, fallback = ""): string {
  const value = record[key];
  return typeof value === "string" ? value : fallback;
}

/** Read a string field from a record, or `null` when absent/non-string. */
export function fieldNullableStr(record: Record<string, unknown>, key: string): string | null {
  const value = record[key];
  return typeof value === "string" ? value : null;
}

/** Read a finite number field from a record, or `null` when absent/invalid. */
export function fieldNumOrNull(record: Record<string, unknown>, key: string): number | null {
  const value = record[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** Equal-jitter backoff: `half + random(half)` of `min(cap, base*2^(attempt-1))`. */
export function equalJitterBackoffMs(attempt: number, base: number, cap: number): number {
  const ceiling = Math.min(cap, base * 2 ** Math.max(0, attempt - 1));
  const half = Math.floor(ceiling / 2);
  return half + Math.floor(Math.random() * half);
}

/** A value that looks like a raw provider key, whatever field it hides in. */
const RAW_KEY_VALUE =
  /^(?:sk|pk|rk|ak)-[A-Za-z0-9_-]{8,}$|^xox[abp]-[A-Za-z0-9-]{8,}$|^gh[pousr]_[A-Za-z0-9]{8,}$|^glpat-[A-Za-z0-9_-]{8,}$/;

export function looksLikeRawKey(value: string): boolean {
  return RAW_KEY_VALUE.test(value.trim());
}
