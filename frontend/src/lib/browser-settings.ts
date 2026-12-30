import type { CapabilitiesReport } from "./multimodal";

/**
 * Honest summary of the browser capability report for the browser settings UI.
 *
 * The capability report is the only authority: a backend reads `available`
 * only when its row says exactly that, and any other status (or a missing row)
 * is folded to `not_configured` so a probe failure or an unknown word can never
 * be promoted to availability. The detail text is the server's own
 * explanation, kept verbatim.
 *
 * Rows are matched by `engine` (the backend's name), and the first row naming
 * a backend wins, matching the server's own first-wins merging. An absent or
 * malformed report therefore claims nothing: every backend reads
 * `not_configured` with an empty detail.
 */

/** The three backends `phoenix-browser` can drive. */
export type BrowserBackend = "agent_browser" | "obscura" | "chrome_cdp";

/** The only states a backend is summarized as. */
export type BrowserBackendStatus = "available" | "not_installed" | "not_configured";

export interface BrowserBackendOption {
  backend: BrowserBackend;
  status: BrowserBackendStatus;
  /** The server's own explanation, verbatim; "" when it reported none. */
  detail: string;
}

export interface BrowserOptions {
  /** One entry per known backend, always in {@link BROWSER_BACKENDS} order. */
  backends: BrowserBackendOption[];
  /** True only when the report marks at least one backend available. */
  anyAvailable: boolean;
}

/** Stable order of the three backends, as the report and the UI list them. */
export const BROWSER_BACKENDS: readonly BrowserBackend[] = [
  "agent_browser",
  "obscura",
  "chrome_cdp",
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function statusOf(value: unknown): BrowserBackendStatus {
  if (value === "available" || value === "not_installed" || value === "not_configured")
    return value;
  return "not_configured";
}

export function browserOptions(report: CapabilitiesReport | null | undefined): BrowserOptions {
  const rows: unknown[] = report && Array.isArray(report.rows) ? report.rows : [];
  const backends = BROWSER_BACKENDS.map((backend): BrowserBackendOption => {
    const row = rows.find((entry) => isRecord(entry) && entry["engine"] === backend);
    if (!isRecord(row)) return { backend, status: "not_configured", detail: "" };
    return {
      backend,
      status: statusOf(row["status"]),
      detail: typeof row["detail"] === "string" ? row["detail"] : "",
    };
  });
  return { backends, anyAvailable: backends.some((option) => option.status === "available") };
}
