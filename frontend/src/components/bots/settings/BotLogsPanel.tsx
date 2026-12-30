"use client";

/**
 * Per-bot logs viewer.
 *
 * Reads the planned `GET /api/bots/{name}/logs` contract through
 * `lib/bot-logs`. The Gateway does not serve that route today, so a 404 renders
 * the honest "not reported by this Gateway" banner with the viewer disabled;
 * every other failure shows `errMsg`'s reason and a Retry action.
 *
 * Refresh is explicit. This repo has no shared polling helper (`useAsyncRead`
 * deliberately excludes polling), so no auto-refresh interval is invented
 * here: the level and limit re-run the read through the hook's dependencies,
 * and the component/search filters narrow the page locally so typing never
 * turns into a request per keystroke.
 */

import { AlertTriangle, RefreshCw, Search } from "lucide-react";
import { useState } from "react";

import { Badge, Btn, Field, inputCls } from "@/components/ui";
import {
  BOT_LOG_LEVEL_FILTERS,
  BOT_LOG_LIMITS,
  type BotLogLevel,
  type BotLogLevelFilter,
  type BotLogLimit,
  type BotLogsPage,
  fetchBotLogs,
  filterLogLines,
  logsUnavailableNotice,
} from "@/lib/bot-logs";
import { errMsg } from "@/lib/http";
import { useAsyncRead } from "@/lib/use-async-read";

/** Badge tone per level. Unknown stays neutral: no colour claims a severity. */
const LEVEL_TONE: Record<BotLogLevel, "gray" | "blue" | "amber" | "red"> = {
  debug: "gray",
  info: "blue",
  warn: "amber",
  error: "red",
  unknown: "gray",
};

/** Row edge per level, so severity reads at a glance beside the badge too. */
const LEVEL_EDGE: Record<BotLogLevel, string> = {
  debug: "border-l-border",
  info: "border-l-agent-status-busy/60",
  warn: "border-l-agent-status-attention/70",
  error: "border-l-agent-status-error/80",
  unknown: "border-l-border",
};

export interface BotLogsPanelProps {
  /** Bot name; the client path-encodes it. */
  name: string;
}

export function BotLogsPanel({ name }: BotLogsPanelProps) {
  const [level, setLevel] = useState<BotLogLevelFilter>("ALL");
  const [component, setComponent] = useState("");
  const [search, setSearch] = useState("");
  const [limit, setLimit] = useState<BotLogLimit>(100);

  const { read, reload } = useAsyncRead<BotLogsPage>({
    // Only the server-side filters are dependencies: the component and search
    // boxes narrow the page locally instead of firing a request per keystroke.
    load: () => fetchBotLogs(name, { level, limit }),
    deps: [name, level, limit],
    toReason: errMsg,
  });

  const page = read.state === "ok" ? read.value : null;
  const unavailable = page !== null && !page.available;
  const notice = page === null ? null : logsUnavailableNotice(page);
  // A level choice can only narrow on a level the Gateway actually reported.
  // When every served line is "unknown", a non-ALL choice would hide the whole
  // log for a level the server never claimed - so the selector is disabled
  // with that reason, and a choice left from an earlier page is dropped.
  const levelReported = page !== null && page.lines.some((line) => line.level !== "unknown");
  if (page !== null && !levelReported && level !== "ALL") setLevel("ALL");
  const visible =
    page === null ? [] : filterLogLines(page.lines, { level, component, search }).slice(0, limit);
  const loading = read.state === "loading";

  return (
    <section
      className="space-y-4 rounded-xl border border-border/60 bg-card/40 p-4"
      data-panel="bot-logs"
    >
      <header className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
            Logs
          </h2>
          <p className="mt-0.5 text-xs text-muted-foreground">
            Per-bot log lines as the Gateway reports them. A field the Gateway did not send is shown
            as not reported, never filled in.
          </p>
        </div>
        <Btn
          variant="ghost"
          onClick={() => reload()}
          disabled={loading}
          title={
            unavailable
              ? "Retry: the Gateway may have started reporting logs."
              : "Read the logs again"
          }
        >
          <RefreshCw className={`size-3 ${loading ? "animate-spin" : ""}`} /> Refresh
        </Btn>
      </header>

      {/* Filters only exist for a viewer that can show lines. When the
          endpoint is unavailable they are a disabled grid of controls that
          do nothing, so the honest notice below is the whole panel. */}
      {!unavailable && (
        <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
          <Field
            label="Level"
            hint={
              page !== null && !levelReported
                ? "No served line carries a level, so only ALL can match."
                : undefined
            }
          >
            <select
              className={inputCls}
              value={level}
              disabled={unavailable || !levelReported}
              title={
                page !== null && !levelReported
                  ? "The Gateway reported no level on any line; a level choice would empty the log."
                  : undefined
              }
              onChange={(event) => setLevel(event.target.value as BotLogLevelFilter)}
            >
              {BOT_LOG_LEVEL_FILTERS.map((choice) => (
                <option key={choice} value={choice}>
                  {choice}
                </option>
              ))}
            </select>
          </Field>

          <Field label="Component" hint="Exact name, case-insensitive.">
            <input
              className={inputCls}
              value={component}
              disabled={unavailable}
              placeholder="All components"
              onChange={(event) => setComponent(event.target.value)}
            />
          </Field>

          <Field label="Search" hint="Matches the reported text.">
            <div className="relative">
              <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
              <input
                className={`${inputCls} pl-8`}
                value={search}
                disabled={unavailable}
                placeholder="Search lines…"
                aria-label="Search log lines"
                onChange={(event) => setSearch(event.target.value)}
              />
            </div>
          </Field>

          <Field label="Limit">
            <select
              className={inputCls}
              value={limit}
              disabled={unavailable}
              onChange={(event) => setLimit(Number(event.target.value) as BotLogLimit)}
            >
              {BOT_LOG_LIMITS.map((choice) => (
                <option key={choice} value={choice}>
                  {choice}
                </option>
              ))}
            </select>
          </Field>
        </div>
      )}

      {loading && (
        <output className="block text-sm text-muted-foreground">Reading the per-bot log…</output>
      )}

      {read.state === "error" && (
        <div
          className="rounded-lg border border-destructive/40 bg-destructive/5 p-3 text-xs text-destructive"
          role="alert"
        >
          <p className="flex items-start gap-2">
            <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
            <span>
              Could not read the per-bot logs: <span className="font-mono">{read.reason}</span>
            </span>
          </p>
          <Btn variant="ghost" className="mt-2" onClick={() => reload()}>
            <RefreshCw className="size-3" /> Retry
          </Btn>
        </div>
      )}

      {notice !== null && (
        <output className="block rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 px-3 py-2 text-xs text-agent-status-attention">
          {notice} The viewer is disabled until the endpoint answers.
        </output>
      )}

      {page?.available &&
        (visible.length === 0 ? (
          <p className="text-xs italic text-muted-foreground">
            {page.lines.length === 0
              ? "No log lines reported."
              : "No log lines match these filters."}
          </p>
        ) : (
          <ul
            className="max-h-[28rem] space-y-1 overflow-auto font-mono text-xs"
            aria-label="Per-bot log lines"
          >
            {visible.map((line) => (
              <li
                key={`${line.at}-${line.level}-${line.component ?? ""}-${line.message ?? ""}`}
                className={`flex flex-wrap items-start gap-2 rounded-lg border border-border/40 border-l-2 px-2 py-1.5 ${LEVEL_EDGE[line.level]}`}
              >
                <span className="w-36 shrink-0 truncate text-muted-foreground" title={line.at}>
                  {line.at}
                </span>
                <Badge
                  tone={LEVEL_TONE[line.level]}
                  title={
                    line.level === "unknown"
                      ? "The Gateway did not report a recognized level."
                      : undefined
                  }
                >
                  {line.level}
                </Badge>
                <span
                  className="w-24 shrink-0 truncate text-muted-foreground"
                  title={line.component ?? "not reported"}
                >
                  {line.component ?? "not reported"}
                </span>
                <span className="min-w-0 flex-1 whitespace-pre-wrap break-words">
                  {line.message ?? "not reported"}
                </span>
              </li>
            ))}
          </ul>
        ))}
    </section>
  );
}
