/**
 * Honest summary of the computer-use capability report for the settings panel.
 *
 * The report's `computer_use` row is the only authority: the capability is
 * enabled only when that row's status is exactly `available`, the backend is
 * named `native` only when an available row names it (the `engine` the
 * capability rows use, or a dedicated `backend` field when no engine is
 * reported), and the platform note is the server's own detail/note text kept
 * verbatim. `fake` is a Rust-test backend and is never claimed here, and an
 * unrecognized status or backend name is never promoted.
 *
 * An absent or malformed report therefore claims nothing: disabled, no
 * backend, no note and no model.
 */

/** The only production backend; `fake` exists for the Rust tests. */
export type ComputerUseBackend = "native";

/** The part of a capability report this summary reads. */
export interface ComputerUseReport {
  rows?: readonly unknown[] | null;
}

export interface ComputerUseOptions {
  /** True only when the report's computer_use row says `available`. */
  enabled: boolean;
  /** `native` only when an available row names it; null otherwise. */
  backend: ComputerUseBackend | null;
  /** The server's own detail/note text, verbatim; "" when it reported none. */
  platformNote: string;
  /** The GUI model named on an available row; null otherwise. */
  model: string | null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** The first string-valued field among `keys`, in order; "" when none is a string. */
function firstText(row: Record<string, unknown>, keys: readonly string[]): string {
  for (const key of keys) {
    const value = row[key];
    if (typeof value === "string") return value;
  }
  return "";
}

export function computerUseOptions(
  report: ComputerUseReport | null | undefined,
): ComputerUseOptions {
  const rows: readonly unknown[] = Array.isArray(report?.rows) ? report.rows : [];
  const row = rows.find((entry) => isRecord(entry) && entry["capability"] === "computer_use");
  if (!isRecord(row)) return { enabled: false, backend: null, platformNote: "", model: null };
  const available = row["status"] === "available";
  const model = row["model"];
  return {
    enabled: available,
    backend: available && firstText(row, ["engine", "backend"]) === "native" ? "native" : null,
    platformNote: firstText(row, ["detail", "note"]),
    model: available && typeof model === "string" && model !== "" ? model : null,
  };
}
