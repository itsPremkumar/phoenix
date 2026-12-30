/**
 * Shared presentation primitives for the bot detail page.
 *
 * These were lifted out of `BotDetailView.tsx` because the page now renders a
 * dozen independent sections and each one has to make the same four decisions
 * (loading / failed / empty / present) in the same words. Inlining them a
 * second time is exactly how a "Projects (0)" header ends up sitting above a
 * failed read — the label and the state drift apart with nothing failing.
 *
 * Ownership rules:
 *   - `Section` owns the failed-read sentence. A panel must never render its
 *     own "nothing here" for a read that did not answer.
 *   - `Row` owns "not reported". `null` and `""` both render the words, never
 *     a blank cell that reads as a value the server actually sent.
 *   - `StatusBadge` owns enum tone **and** the unknown-enum marker, so a status
 *     from a newer Gateway is shown verbatim instead of being snapped to a
 *     colour this build picked.
 *   - `Notice` is for a *disclosure beside data that did arrive* (a partial
 *     list, a filter's hidden rows) — not for a failed read, which is always a
 *     `Section`.
 */

"use client";

import { AlertTriangle, Info } from "lucide-react";
import Link from "@/components/Link";

import type { DetailState } from "@/lib/bot-detail";
import type { BotSmokeBadgeView } from "@/lib/bots";
import { readStatus } from "@/lib/status-vocabulary";
import { type WorkspaceView, workspaceViewUrl } from "@/lib/workspace-view";

export type Tone = "neutral" | "good" | "warn" | "bad";

/** Map the loading states used by read hooks into the detail section contract. */
export function sectionReadState<T>(
  read: DetailState<T> | { state: "idle" | "loading" },
): DetailState<T> | { state: "loading" } {
  if (read.state === "ok") return { state: "ok", value: read.value };
  if (read.state === "error") return { state: "error", reason: read.reason };
  return { state: "loading" };
}

/** The status vocabulary this build knows how to colour. */
export const KNOWN_STATUSES = ["active", "paused", "disabled"] as const;

/**
 * Section wrapper that owns the loading / error / empty / present decision, so
 * no individual panel can accidentally render "nothing here" when the truth is
 * "this read failed".
 *
 * Generic over the section's value type: `children` is only ever invoked in the
 * `ok` branch, with the settled value, so a panel physically cannot render
 * against a value that does not exist.
 */
export function Section<T>({
  title,
  state,
  children,
  emptyText,
  action,
}: {
  title: string;
  state: DetailState<T> | { state: "loading" };
  children?: (value: T) => React.ReactNode;
  emptyText?: string;
  /** Rendered in the header — a link out to the surface that owns this data. */
  action?: React.ReactNode;
}) {
  const tone =
    state.state === "error"
      ? "border-destructive/40 bg-destructive/5"
      : "border-border/60 bg-card/40";

  return (
    <section className={`rounded-xl border ${tone} p-4`}>
      <div className="mb-3 flex items-start justify-between gap-3">
        <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
          {title}
        </h2>
        {action}
      </div>

      {state.state === "loading" && (
        <output className="block text-sm text-muted-foreground">Loading…</output>
      )}

      {state.state === "error" && (
        <p className="text-sm text-destructive flex items-start gap-2" role="alert">
          <AlertTriangle className="size-3.5 mt-0.5 shrink-0" />
          <span>
            <span className="font-medium">Could not load this section.</span> The gateway said:{" "}
            <span className="font-mono text-xs">{state.reason}</span>
          </span>
        </p>
      )}

      {state.state === "ok" && !children && emptyText && (
        <p className="text-sm text-muted-foreground">{emptyText}</p>
      )}

      {state.state === "ok" && children?.(state.value)}
    </section>
  );
}

/**
 * One Ownership row: the resource, the words that answer it and the read that
 * answers it.
 *
 * `value` may be null (the primitive then owns the "not reported" wording),
 * but callers that know WHY a value is absent pass the sentence itself, so the
 * row can never shrink to a bare placeholder.
 */
export function OwnedResource({
  resource,
  value,
  source,
}: {
  resource: string;
  value: string | null;
  source: string;
}) {
  return (
    <div className="min-w-0 border-b border-border/40 pb-1.5">
      <dt className="text-xs text-muted-foreground">{resource}</dt>
      <dd className="break-words text-sm">
        {value ?? <span className="italic text-muted-foreground">not reported</span>}
      </dd>
      <dd className="text-xs text-muted-foreground/80">{source}</dd>
    </div>
  );
}

/** One labelled value. `null` renders "not reported", never an empty cell. */
export function Row({ label, value }: { label: string; value: string | null | undefined }) {
  return (
    <div className="flex items-start justify-between gap-4 py-1.5 border-b border-border/40 last:border-0">
      <span className="text-xs text-muted-foreground shrink-0">{label}</span>
      <span
        className={`text-xs text-right break-words ${value ? "text-foreground" : "text-muted-foreground italic"}`}
      >
        {value || "not reported"}
      </span>
    </div>
  );
}

/**
 * A count that may not have been measured.
 *
 * Deliberately takes `number | null`: a caller that could reach for `?? 0`
 * would turn "the Gateway sent no counter" into a measured zero, which is the
 * single most common way a detail page fabricates state.
 */
export function CountRow({ label, value }: { label: string; value: number | null }) {
  return <Row label={label} value={value === null ? null : String(value)} />;
}

export function TagList({ items, empty }: { items: string[]; empty: string }) {
  if (!items.length) return <p className="text-sm text-muted-foreground">{empty}</p>;
  return (
    <div className="flex flex-wrap gap-1.5">
      {items.map((t) => (
        <span
          key={t}
          className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 text-xs font-mono"
        >
          {t}
        </span>
      ))}
    </div>
  );
}

const TONE_CLS: Record<Tone, string> = {
  good: "border-agent-status-online/40 text-agent-status-online bg-agent-status-online/10",
  warn: "border-agent-status-attention/40 text-agent-status-attention bg-agent-status-attention/10",
  bad: "border-destructive/40 text-destructive bg-destructive/10",
  neutral: "border-border/60 text-muted-foreground bg-muted/30",
};

export function StatusBadge({
  status,
  known,
  tone,
}: {
  status: string | null;
  known?: boolean;
  tone?: Tone;
}) {
  // Absent is "not reported"; a value this build does not know stays verbatim
  // with a marker, never snapped to a known state.
  const reading = readStatus(status, KNOWN_STATUSES);
  if (reading.reported === null)
    return (
      <span className={`rounded-full border px-2 py-0.5 text-xs font-medium ${TONE_CLS.neutral}`}>
        {reading.label}
      </span>
    );
  return (
    <span
      className={`rounded-full border px-2 py-0.5 text-xs font-medium ${TONE_CLS[tone ?? "neutral"]}`}
    >
      {reading.label}
      {known === false && <span className="ml-1 opacity-70">(unknown to this build)</span>}
    </span>
  );
}

/**
 * The bot-profile status badge: the one place the registry `status` vocabulary
 * is mapped to a colour. An unrecognised status is real server state, so it is
 * shown verbatim with a marker — never snapped to "active".
 */
export function BotStatusBadge({ status }: { status: string | null }) {
  const reading = readStatus(status, KNOWN_STATUSES);
  const tone: Tone =
    reading.reported === "active"
      ? "good"
      : reading.reported === "paused"
        ? "warn"
        : reading.reported === "disabled"
          ? "bad"
          : "neutral";
  return <StatusBadge status={reading.reported} known={reading.known} tone={tone} />;
}

/**
 * The bot's verification badge: the one place the *smoke* vocabulary is
 * mapped to a colour.
 *
 * Unlike `BotStatusBadge`, the words come from the client
 * (`lib/bots.ts` → `botSmokeBadge`) so "created · unverified" → "smoke passed"
 * is pinned by tests that never mount React. This primitive only paints the
 * view-model — it never invents a verdict a probe did not record.
 */
export function SmokeBadge({ badge }: { badge: BotSmokeBadgeView }) {
  const tone: Tone =
    badge.state === "passed"
      ? "good"
      : badge.state === "failed"
        ? "bad"
        : badge.state === "timeout"
          ? "warn"
          : "neutral";
  // "created · unverified" is a claim about what was never measured, so it
  // needs a sentence: unverified means no probe has been recorded, not that
  // the bot failed one. A recorded verdict keeps its own detail.
  const title =
    badge.detail ??
    (badge.state === "unverified"
      ? "No smoke probe has been recorded for this bot, so its runtime behavior is unverified. Run one from More → Run smoke."
      : undefined);
  return (
    <span
      className={`rounded-full border px-2 py-0.5 text-xs font-medium ${TONE_CLS[tone]}`}
      title={title}
    >
      {badge.label}
      {badge.runId && <span className="ml-1 font-mono opacity-80">{badge.runId}</span>}
    </span>
  );
}

/**
 * A neutral badge carrying a server string verbatim.
 *
 * Used for room `mode` / `lifecycle`, employment `state`, kanban `status` and
 * event `event_type` — four vocabularies this build has no authority to rank,
 * so all four render the same way rather than borrowing a colour scale nobody
 * declared.
 */
export function VerbatimBadge({ value, empty }: { value: string | null; empty: string }) {
  if (value === null || value === "")
    return <span className="text-xs italic text-muted-foreground">{empty}</span>;
  return (
    <span className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 font-mono text-xs">
      {value}
    </span>
  );
}

/** A disclosure rendered *beside data that did arrive*. Not a failed read. */
export function Notice({ children, tone = "neutral" }: { children: React.ReactNode; tone?: Tone }) {
  const icon =
    tone === "neutral" ? (
      <Info className="size-3.5 mt-0.5 shrink-0" />
    ) : (
      <AlertTriangle className="size-3.5 mt-0.5 shrink-0" />
    );
  return (
    <p className={`rounded-lg border px-3 py-2 text-xs flex items-start gap-2 ${TONE_CLS[tone]}`}>
      {icon}
      <span>{children}</span>
    </p>
  );
}

/**
 * An honest empty list.
 *
 * `list === null` and `list.length === 0` are different facts and get
 * different sentences, because "the Gateway sent no list" and "the list is
 * empty" lead to opposite conclusions.
 */
export function ListState<T>({
  list,
  emptyText,
  noListText,
  children,
}: {
  list: T[] | null;
  emptyText: string;
  noListText: string;
  children: (rows: T[]) => React.ReactNode;
}) {
  if (list === null) return <p className="text-sm text-muted-foreground italic">{noListText}</p>;
  if (!list.length) return <p className="text-sm text-muted-foreground">{emptyText}</p>;
  return <>{children(list)}</>;
}

/**
 * A collapsed "how this is read" disclosure.
 *
 * Long server policy prose ("employment is indexed on ...") is documentation,
 * not data: it belongs behind a summary an operator can open, not in the
 * reading path of the values it explains. `<details>` keeps it in the DOM and
 * keyboard-accessible without any state.
 */
export function InfoDisclosure({
  summary = "How this is read",
  children,
}: {
  summary?: string;
  children: React.ReactNode;
}) {
  return (
    <details className="rounded-lg border border-border/60 bg-muted/20 px-3 py-2 text-xs text-muted-foreground">
      <summary className="cursor-pointer select-none font-medium">{summary}</summary>
      <div className="mt-1.5 leading-relaxed">{children}</div>
    </details>
  );
}

/** A heading that groups several sections inside one tab. */
export function GroupHeading({ children }: { children: React.ReactNode }) {
  return (
    <h2 className="flex items-center gap-2 border-b border-border/60 pb-1 text-xs font-bold uppercase tracking-wider text-muted-foreground lg:col-span-2">
      {children}
    </h2>
  );
}

/** A link out to the workspace view that owns a deeper record for this data. */
export function ViewLink({ view, children }: { view: WorkspaceView; children: React.ReactNode }) {
  return (
    <Link
      href={workspaceViewUrl(view)}
      className="shrink-0 rounded-md border border-border/60 px-2 py-0.5 text-xs text-muted-foreground hover:bg-muted/40 hover:text-foreground"
    >
      {children}
    </Link>
  );
}
