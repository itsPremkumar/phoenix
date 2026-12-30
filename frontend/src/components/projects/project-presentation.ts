/**
 * Pure presentation helpers for the Projects command center.
 *
 * Every helper here keeps the same three-state vocabulary the rest of the
 * product uses: a measured value is rendered as itself (including a real `0`),
 * an unreported value becomes the words "not reported", and a failed read is
 * never folded into either. Nothing in this module reads the network.
 */

/** A count as the operator should read it: a number, or the honest absence. */
export function formatCount(value: number | null): string {
  return value === null ? "not reported" : String(value);
}

/**
 * A count that is only a lower bound because some rows could not be read.
 *
 * `unknown > 0` with a confirmed count of zero is NOT "zero crews" — it is
 * "nobody confirmed a crew, and some projects were not read". Returning `null`
 * makes the caller render "not reported" instead of a confident 0. A positive
 * confirmed count is still useful, so it is returned and the caller labels the
 * unresolved remainder beside it.
 */
export function partialCount(value: number, unknown: number): number | null {
  return unknown > 0 && value === 0 ? null : value;
}

/** Two-letter initials for an agent face; never an empty string. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "?";
  const first = words[0] ?? "";
  const last = words[words.length - 1] ?? first;
  if (words.length === 1) return first.slice(0, 2).toUpperCase();
  return `${first.charAt(0)}${last.charAt(0)}`.toUpperCase();
}

/**
 * The status dot's colour, in the same semantic vocabulary as the rest.
 *
 * An empty or unrecognised status is deliberately grey: the old list painted
 * everything except `archived` green, which asserted liveness for a field the
 * server may never have sent.
 */
export function projectStatusDotClass(status: string): string {
  const value = status.trim().toLowerCase();
  if (value === "active" || value === "running" || value === "online")
    return "bg-agent-status-online";
  if (value === "paused") return "bg-agent-status-paused";
  if (value === "archived" || value === "offline") return "bg-agent-status-offline";
  if (value === "error" || value === "failed") return "bg-agent-status-error";
  if (value === "blocked" || value === "attention") return "bg-agent-status-attention";
  return "bg-agent-status-offline";
}

/** One readable line for a value, never JSON syntax. */
function readable(value: unknown): string {
  if (value === null || value === undefined) return "not reported";
  if (Array.isArray(value)) {
    if (value.length === 0) return "empty list";
    const primitive = value.every(
      (item) => item === null || ["string", "number", "boolean"].includes(typeof item),
    );
    return primitive ? value.map((item) => String(item)).join(", ") : `${value.length} items`;
  }
  if (typeof value === "object") {
    const keys = Object.keys(value as Record<string, unknown>);
    return keys.length === 0 ? "empty object" : `${keys.length} fields`;
  }
  return scalarText(value);
}

/**
 * A primitive as text. `String(value)` is not called directly on the leftover
 * `unknown`: an object would stringify to "[object Object]", so every branch is
 * narrowed and the default reports the value it cannot render.
 */
function scalarText(value: unknown): string {
  switch (typeof value) {
    case "string":
      return value.trim() ? value : "empty";
    case "number":
    case "boolean":
    case "bigint":
      return String(value);
    case "symbol":
      return value.toString();
    case "function":
      return `function ${value.name || "anonymous"}`;
    default:
      return "not reported";
  }
}

/** Flatten arbitrary presentation values into labelled rows (two levels deep). */
export function presentationRows(
  value: Record<string, unknown>,
  prefix = "",
  depth = 0,
): Array<{ label: string; value: string }> {
  if (depth >= 2) {
    return [{ label: prefix || "presentation", value: readable(value) }];
  }
  const rows: Array<{ label: string; value: string }> = [];
  for (const [key, entry] of Object.entries(value)) {
    const label = prefix ? `${prefix}.${key}` : key;
    if (entry && typeof entry === "object" && !Array.isArray(entry)) {
      rows.push(...presentationRows(entry as Record<string, unknown>, label, depth + 1));
    } else {
      rows.push({ label, value: readable(entry) });
    }
  }
  return rows;
}
