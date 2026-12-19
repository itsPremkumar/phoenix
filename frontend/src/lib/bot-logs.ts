/**
 * Per-bot logs: the planned Gateway contract
 *
 *   GET /api/bots/{name}/logs?level=&component=&limit=
 *     -> { lines: [{ at, level, component, message }], next_cursor? }
 *
 * No Gateway route serves this today (the only logs surface in the tree is
 * `GET /api/jobs/{job_id}/logs`), so this client is written against the
 * contract above and the panel is honest about the endpoint being absent.
 *
 * The parser is tolerant of shapes, never of facts:
 *
 *  - A missing timestamp reads "not reported"; a level outside the four
 *    canonical names is "unknown". Neither is guessed from a plausible
 *    alternative key (`timestamp`, `severity`, `source`, `msg`, ...).
 *  - `component`/`message` are `null` when the Gateway omitted them.
 *  - A non-array `lines` value is an empty page, not a crash and not a
 *    fabricated row.
 *  - A 404 from the route is the "not reported by this Gateway" answer;
 *    every other failure is rethrown so the panel can show `errMsg`'s reason.
 */

import { ApiError, get } from "./http";

/** The level names the contract uses. */
export const BOT_LOG_LEVELS = ["debug", "info", "warn", "error"] as const;
export type BotLogLevel = (typeof BOT_LOG_LEVELS)[number] | "unknown";

/** The level selector's choices, lowest rank first. */
export const BOT_LOG_LEVEL_FILTERS = ["ALL", "DEBUG", "INFO", "WARN", "ERROR"] as const;
export type BotLogLevelFilter = (typeof BOT_LOG_LEVEL_FILTERS)[number];

/** The page sizes the viewer offers. */
export const BOT_LOG_LIMITS = [50, 100, 200, 500] as const;
export type BotLogLimit = (typeof BOT_LOG_LIMITS)[number];

/** The sentence the panel shows when the Gateway has no per-bot logs route. */
export const BOT_LOGS_UNAVAILABLE = "Per-bot logs are not reported by this Gateway.";

/** One reported line. Only the contract's four fields are carried. */
export interface BotLogLine {
  /** The Gateway's own value, verbatim; "not reported" when it omitted one. */
  at: string;
  /** One of the canonical levels, or "unknown" when it reported another word. */
  level: BotLogLevel;
  /** The emitting component, or `null` when it was not reported. */
  component: string | null;
  /** The line's text, or `null` when it was not reported. */
  message: string | null;
}

/** One answer from the logs route. */
export interface BotLogsPage {
  /** False only for the 404 answer: the Gateway does not report per-bot logs. */
  available: boolean;
  lines: BotLogLine[];
  /** The server's next-page cursor, or `null` when it sent none. */
  next_cursor: string | null;
}

export interface BotLogsFilters {
  /** ALL (the default) sends no level parameter. */
  level?: BotLogLevelFilter;
  /** Sent only when non-blank. */
  component?: string;
  /** Sent only when finite. */
  limit?: number;
}

/** The client-side narrowing the panel applies to one page. */
export interface BotLogsFilterState {
  level: BotLogLevelFilter;
  component: string;
  search: string;
}

/**
 * The accumulated tail of pages. `cursor` is the last server cursor merged,
 * which is the only page identity the contract gives us.
 */
export interface BotLogTail {
  lines: BotLogLine[];
  cursor: string | null;
}

function recordOf(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

/** A non-blank string, verbatim; otherwise `null`. */
function textOf(value: unknown): string | null {
  return typeof value === "string" && value.trim() !== "" ? value : null;
}

/** Canonical level, case-insensitively; anything else is "unknown". */
export function normalizeLogLevel(value: unknown): BotLogLevel {
  if (typeof value !== "string") return "unknown";
  const level = value.trim().toLowerCase();
  return (BOT_LOG_LEVELS as readonly string[]).includes(level) ? (level as BotLogLevel) : "unknown";
}

/**
 * One row -> one line, or `null` when the row carries no line at all.
 *
 * A string row is its own message (the other fields were simply not
 * reported); an object row reads only the contract's keys.
 */
export function parseBotLogLine(raw: unknown): BotLogLine | null {
  if (typeof raw === "string") {
    return raw.trim() === ""
      ? null
      : { at: "not reported", level: "unknown", component: null, message: raw };
  }
  const row = recordOf(raw);
  if (!row) return null;
  return {
    at: textOf(row["at"]) ?? "not reported",
    level: normalizeLogLevel(row["level"]),
    component: textOf(row["component"]),
    message: textOf(row["message"]),
  };
}

/** The lines of an envelope, tolerating a bare array and skipping non-lines. */
export function parseBotLogLines(body: unknown): BotLogLine[] {
  const record = recordOf(body);
  const rows: unknown[] = Array.isArray(body)
    ? body
    : Array.isArray(record?.["lines"])
      ? record["lines"]
      : [];
  const lines: BotLogLine[] = [];
  for (const row of rows) {
    const line = parseBotLogLine(row);
    if (line !== null) lines.push(line);
  }
  return lines;
}

/** Map the route's envelope onto a page; an unreadable body is an empty page. */
export function parseBotLogsPage(body: unknown): BotLogsPage {
  return {
    available: true,
    lines: parseBotLogLines(body),
    next_cursor: textOf(recordOf(body)?.["next_cursor"]),
  };
}

/** The unavailable banner's sentence, or `null` when the route answered. */
export function logsUnavailableNotice(page: Pick<BotLogsPage, "available">): string | null {
  return page.available ? null : BOT_LOGS_UNAVAILABLE;
}

const KNOWN_LEVEL_RANK: Record<(typeof BOT_LOG_LEVELS)[number], number> = {
  debug: 10,
  info: 20,
  warn: 30,
  error: 40,
};

/**
 * Severity rank for ordering/filtering, or `null` for "unknown": an
 * unrecognized level has no place on the scale and is never claimed to be
 * at or above a threshold.
 */
export function levelRank(level: BotLogLevel): number | null {
  return level === "unknown" ? null : KNOWN_LEVEL_RANK[level];
}

/** Does a line meet the selector's minimum level? ALL keeps unknown levels too. */
export function matchesLevelFilter(level: BotLogLevel, filter: BotLogLevelFilter): boolean {
  if (filter === "ALL") return true;
  const rank = levelRank(level);
  const minimum = levelRank(filter.toLowerCase() as BotLogLevel);
  return rank !== null && minimum !== null && rank >= minimum;
}

/** Case-insensitive search over exactly the fields that were reported. */
export function matchesSearch(line: BotLogLine, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (needle === "") return true;
  return [line.at, line.level, line.component ?? "", line.message ?? ""].some((field) =>
    field.toLowerCase().includes(needle),
  );
}

/** Exact, case-insensitive component match; blank means no filter. */
export function matchesComponent(component: string | null, filter: string): boolean {
  const wanted = filter.trim().toLowerCase();
  if (wanted === "") return true;
  return component !== null && component.toLowerCase() === wanted;
}

/** Apply the level, component and search filters in that order. */
export function filterLogLines(
  lines: readonly BotLogLine[],
  filters: BotLogsFilterState,
): BotLogLine[] {
  return lines.filter(
    (line) =>
      matchesLevelFilter(line.level, filters.level) &&
      matchesComponent(line.component, filters.component) &&
      matchesSearch(line, filters.search),
  );
}

export function emptyLogTail(): BotLogTail {
  return { lines: [], cursor: null };
}

/**
 * Append a page to a tail, deduping by cursor.
 *
 * The cursor is the only page identity the contract reports. A page whose
 * cursor is where this tail already ends is the same page seen twice (a
 * repeated poll), so it is a no-op. Identical line *content* under a
 * different cursor is kept: two equal-looking log lines are not proof they
 * are the same line, and dropping one would lose a real event.
 */
export function mergeLogTail(
  tail: BotLogTail,
  page: Pick<BotLogsPage, "lines" | "next_cursor">,
): BotLogTail {
  if (page.next_cursor !== null && page.next_cursor === tail.cursor) return tail;
  return {
    lines: [...tail.lines, ...page.lines],
    cursor: page.next_cursor ?? tail.cursor,
  };
}

const botLogsPath = (name: string) => `/bots/${encodeURIComponent(name)}/logs`;

/**
 * Read one page of a bot's logs.
 *
 * Only parameters with a real value are sent: ALL is the absence of a level
 * filter, a blank component is no component filter, and a non-finite limit is
 * no limit. A 404 resolves to `{ available: false }` (the route does not
 * exist on this Gateway); any other rejection propagates.
 */
export async function fetchBotLogs(
  name: string,
  filters: BotLogsFilters = {},
): Promise<BotLogsPage> {
  const params = new URLSearchParams();
  const level = filters.level ?? "ALL";
  if (level !== "ALL") params.set("level", level.toLowerCase());
  const component = filters.component?.trim();
  if (component) params.set("component", component);
  if (typeof filters.limit === "number" && Number.isFinite(filters.limit)) {
    params.set("limit", String(Math.trunc(filters.limit)));
  }
  const query = params.toString();
  try {
    return parseBotLogsPage(await get<unknown>(`${botLogsPath(name)}${query ? `?${query}` : ""}`));
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) {
      return { available: false, lines: [], next_cursor: null };
    }
    throw error;
  }
}
