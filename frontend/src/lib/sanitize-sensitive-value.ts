import { asRecord } from "./api-envelope";
import { looksLikeRawKey } from "./coerce";

const MAX_SANITIZE_DEPTH = 6;

export interface SensitiveValuePolicy {
  isSensitiveField(name: string): boolean;
  preserveSensitiveValue?: (name: string, value: unknown) => boolean;
}

/** Recursively remove secret fields and raw-key-shaped strings. */
export function sanitizeSensitiveValue(
  value: unknown,
  policy: SensitiveValuePolicy,
  depth = 0,
): unknown {
  if (depth > MAX_SANITIZE_DEPTH) return undefined;
  if (Array.isArray(value)) {
    return value
      .map((item) => sanitizeSensitiveValue(item, policy, depth + 1))
      .filter((item) => item !== undefined);
  }
  const record = asRecord(value);
  if (record === null) {
    if (typeof value === "string" && looksLikeRawKey(value)) return undefined;
    return value;
  }
  const out: Record<string, unknown> = {};
  for (const [name, entry] of Object.entries(record)) {
    if (policy.isSensitiveField(name)) {
      if (policy.preserveSensitiveValue?.(name, entry)) out[name] = entry;
      continue;
    }
    const clean = sanitizeSensitiveValue(entry, policy, depth + 1);
    if (clean !== undefined) out[name] = clean;
  }
  return out;
}
