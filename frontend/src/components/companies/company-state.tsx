/**
 * Presentational primitives shared by the Companies command center.
 *
 * They carry the section's visual and honesty rules rather than any data:
 * every card is a `CompanyCard` (one h2 per card), every independent read is a
 * `CompanyReadState` (skeleton while loading, the reason plus Retry on
 * failure, an explicit empty slot when the server said "none"), and every
 * count is a `MeasuredCount` so an unreported number can never render as 0.
 *
 * Deliberately dependency-free apart from React types: the unit suite imports
 * and renders this module to assert those states, and a screen component with
 * API imports could not be rendered in isolation.
 */
import type { ReactElement, ReactNode } from "react";

/** The focus treatment every interactive element in this section shares. */
export const focusRing =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas";

/** A titled card: the section's second level of hierarchy, one h2 each. */
export function CompanyCard({
  title,
  hint,
  actions,
  children,
}: {
  title: string;
  hint?: string | undefined;
  actions?: ReactNode;
  children: ReactNode;
}): ReactElement {
  return (
    <section className="rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4 space-y-3">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-sm font-semibold text-agent-ink-primary">{title}</h2>
          {hint ? <p className="mt-0.5 text-xs text-agent-ink-tertiary">{hint}</p> : null}
        </div>
        {actions ? (
          <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>
        ) : null}
      </div>
      {children}
    </section>
  );
}

/**
 * One independent read, in exactly one of four states.
 *
 * `error` wins over `empty` on purpose: a failed read means nothing is known
 * about the collection, while an empty collection is a measurement saying
 * "there are none". Rendering the second for the first is the bug this
 * component exists to make impossible.
 */
export function CompanyReadState({
  what,
  loading = false,
  error = null,
  errorTitle,
  onRetry,
  empty = null,
  children = null,
}: {
  /** The read, named like a route: "the company list", "this company". */
  what: string;
  loading?: boolean;
  error?: string | null;
  /** Overrides "Could not read {what}." for a failed write, which is not a read. */
  errorTitle?: string | undefined;
  onRetry?: (() => void) | undefined;
  empty?: ReactNode;
  children?: ReactNode;
}): ReactElement {
  if (loading) {
    return (
      <output aria-live="polite" aria-busy="true" className="block space-y-2">
        <p className="text-xs text-agent-ink-tertiary">Reading {what}…</p>
        {[0, 1, 2].map((row) => (
          <div
            key={row}
            className="space-y-2 rounded-xl border border-agent-line-subtle bg-agent-surface-card p-3 motion-safe:animate-pulse"
          >
            <div className="h-3 w-1/3 rounded bg-agent-line-subtle" />
            <div className="h-2.5 w-2/3 rounded bg-agent-line-subtle" />
          </div>
        ))}
      </output>
    );
  }
  if (error) {
    return (
      <div className="space-y-1.5 rounded-xl border border-agent-status-attention/40 bg-agent-status-attention/5 px-3 py-2.5 text-xs">
        <p className="font-semibold text-agent-status-attention">
          {errorTitle ?? `Could not read ${what}.`}
        </p>
        <p className="text-agent-ink-secondary">
          {error.trim() ? error : "The Gateway gave no reason, so nothing here is measured."}
        </p>
        {onRetry ? (
          <button
            type="button"
            onClick={onRetry}
            className={`rounded-lg border border-agent-line-subtle px-2.5 py-1 font-semibold text-agent-ink-secondary transition-colors dur-fast hover:bg-agent-surface-raised hover:text-agent-ink-primary ${focusRing}`}
          >
            Try again
          </button>
        ) : null}
      </div>
    );
  }
  if (empty) return <div data-slot="company-read-empty">{empty}</div>;
  return <div data-slot="company-read-content">{children}</div>;
}

/**
 * A count as it is known.
 *
 * `null`/`undefined` is "not reported" - never 0. Zero is a measurement
 * ("there were none") and renders as one.
 */
export function MeasuredCount({
  value,
  noun,
  size = "md",
}: {
  value: number | null | undefined;
  noun?: string | undefined;
  size?: "sm" | "md";
}): ReactElement {
  if (value === null || value === undefined) {
    return <span className="text-xs font-medium text-agent-ink-tertiary">not reported</span>;
  }
  const scale = size === "sm" ? "text-xs" : "text-sm";
  return (
    <span className={`${scale} font-semibold text-agent-ink-primary`}>
      {value.toLocaleString()}
      {noun ? ` ${noun}` : ""}
    </span>
  );
}

/** A small semantic chip. Tones come from the agent status tokens only. */
export function Chip({
  children,
  tone = "neutral",
  title,
}: {
  children: ReactNode;
  tone?: "neutral" | "online" | "attention" | "error" | "paused";
  title?: string | undefined;
}): ReactElement {
  const toneClass: Record<typeof tone, string> = {
    neutral: "border-agent-line-subtle text-agent-ink-secondary",
    online: "border-agent-status-online/40 text-agent-status-online",
    attention: "border-agent-status-attention/40 text-agent-status-attention",
    error: "border-agent-status-error/40 text-agent-status-error",
    paused: "border-agent-status-paused/40 text-agent-status-paused",
  };
  return (
    <span
      title={title}
      className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs font-medium ${toneClass[tone]}`}
    >
      {children}
    </span>
  );
}

/** The dot beside a company or employee: a state, never a decoration. */
export function StateDot({ state }: { state: string }): ReactElement {
  return (
    <span
      aria-hidden="true"
      data-state={state}
      className={`inline-block size-2 shrink-0 rounded-full ${stateDotClass(state)}`}
    />
  );
}

/** The background class for a state, shared by the dot and the list rows. */
function stateDotClass(state: string): string {
  switch (state.toLowerCase()) {
    case "active":
    case "running":
    case "online":
    case "healthy":
      return "bg-agent-status-online";
    case "paused":
    case "draft":
    case "hiring":
    case "sleeping":
      return "bg-agent-status-paused";
    case "degraded":
    case "attention":
    case "busy":
    case "stalled":
      return "bg-agent-status-attention";
    case "error":
    case "failed":
    case "dead":
      return "bg-agent-status-error";
    default:
      return "bg-agent-status-offline";
  }
}

/** A labelled count tile used by the workforce, board and budget cards. */
export function Tile({
  label,
  value,
  sub,
}: {
  label: string;
  value: ReactNode;
  sub?: string | undefined;
}): ReactElement {
  return (
    <div className="rounded-xl border border-agent-line-subtle bg-agent-surface-card p-3">
      <div className="text-xs text-agent-ink-tertiary">{label}</div>
      <div className="mt-0.5 truncate text-sm font-semibold text-agent-ink-primary">{value}</div>
      {sub ? <div className="text-xs text-agent-ink-tertiary">{sub}</div> : null}
    </div>
  );
}

/** A label/value row for details; the unit a disclosure is built from. */
export function FactRow({ label, children }: { label: string; children: ReactNode }): ReactElement {
  return (
    <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1 last:border-0">
      <dt className="shrink-0 text-xs text-agent-ink-tertiary">{label}</dt>
      <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{children}</dd>
    </div>
  );
}

/** A real button with the section's focus treatment and semantic tones. */
export function ActionButton({
  children,
  onClick,
  disabled = false,
  title,
  ariaLabel,
  tone = "neutral",
  className = "",
}: {
  children: ReactNode;
  onClick?: (() => void) | undefined;
  disabled?: boolean;
  title?: string | undefined;
  ariaLabel?: string | undefined;
  tone?: "neutral" | "primary" | "danger";
  className?: string;
}): ReactElement {
  const toneClass: Record<typeof tone, string> = {
    neutral:
      "border-agent-line-subtle text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary",
    primary:
      "border-agent-accent-1 bg-agent-accent-1/10 text-agent-accent-1 hover:bg-agent-accent-1/15",
    danger: "border-agent-status-error/40 text-agent-status-error hover:bg-agent-status-error/10",
  };
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      title={title}
      aria-label={ariaLabel}
      className={`inline-flex items-center justify-center gap-1.5 rounded-xl border px-3 py-2 text-xs font-semibold transition-colors dur-fast disabled:opacity-40 ${toneClass[tone]} ${focusRing} ${className}`}
    >
      {children}
    </button>
  );
}
