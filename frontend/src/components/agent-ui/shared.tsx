"use client";

/**
 * Shared presentation primitives for the Agent Response UI components.
 *
 * The `TONE_*` tables in `lib/ui-catalog` map a tone name onto the Tailwind
 * classes the rest of the app already uses (`text-sky-500`, `bg-sky-500/10`),
 * so an agent-UI card never invents a colour outside the palette. `KIND_TEXT`,
 * `KIND_BG` and `KIND_BORDER` are the stable aliases kept for its importers.
 * `CopyButton` is the one clipboard implementation these cards share:
 * a denied permission surfaces a worded remedy, never a silent no-op.
 */

import { Check, ChevronDown, Coins, Copy, Cpu, type LucideIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Badge } from "@/components/ui";
import { formatCost, formatTokenCount, type RunUsage } from "@/lib/runs";
import { COPIED_FEEDBACK_MS } from "@/lib/timings";
import { TONE_BG, TONE_BORDER, TONE_TEXT } from "@/lib/ui-catalog";

/** Stable aliases for existing importers; the tables live in `lib/ui-catalog`. */
export const KIND_TEXT = TONE_TEXT;
export const KIND_BG = TONE_BG;
export const KIND_BORDER = TONE_BORDER;

/** Renders a lucide icon element. Plain function (not a component) so identity stays stable. */
export function renderLucideIcon(Icon: LucideIcon, className: string): ReactNode {
  return <Icon className={className} aria-hidden="true" />;
}

interface CopyButtonProps {
  /** Text to copy. Empty/whitespace renders nothing — there is nothing to copy. */
  text: string;
  label: string;
  className?: string;
}

/**
 * One-click copy with a transient check. A clipboard failure (a denied
 * permission) renders the error state rather than pretending success —
 * the same rule `lib/peer-network.ts`'s `useCopyButton` enforces.
 */
export function CopyButton({ text, label, className = "" }: CopyButtonProps) {
  const [copied, setCopied] = useState(false);
  const [failed, setFailed] = useState(false);

  if (!text.trim()) return null;

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setFailed(false);
      setCopied(true);
      setTimeout(() => setCopied(false), COPIED_FEEDBACK_MS);
    } catch {
      setCopied(false);
      setFailed(true);
      setTimeout(() => setFailed(false), COPIED_FEEDBACK_MS);
    }
  };

  return (
    <button
      type="button"
      onClick={() => {
        void copy();
      }}
      title={failed ? "Copy failed — check clipboard permission" : label}
      aria-label={label}
      className={`inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 min-h-6 text-[11px] font-medium transition-colors hover:bg-muted/70 ${
        failed ? "text-destructive" : copied ? "text-emerald-500" : "text-muted-foreground"
      } ${className}`}
    >
      {failed ? (
        <Copy className="size-3" />
      ) : copied ? (
        <Check className="size-3" />
      ) : (
        <Copy className="size-3" />
      )}
      <span>{copied ? "Copied" : failed ? "Copy failed" : "Copy"}</span>
    </button>
  );
}

/** Chevron used by collapsible agent-UI blocks. */
export function DisclosureChevron({ open, className = "" }: { open: boolean; className?: string }) {
  return (
    <ChevronDown
      className={`size-3.5 shrink-0 text-muted-foreground transition-transform ${open ? "" : "-rotate-90"} ${className}`.trim()}
      aria-hidden="true"
    />
  );
}

/** Shared header row for file-tool blocks (read/write/edit). */
export function FileHeaderRow(props: {
  open: boolean;
  onToggle: () => void;
  title?: string;
  icon: ReactNode;
  label: string;
  path: string;
  pathIcon: ReactNode;
  children?: ReactNode;
  copyLabel?: string;
}) {
  const {
    open,
    onToggle,
    title,
    icon,
    label,
    path,
    pathIcon,
    children,
    copyLabel = "Copy file path",
  } = props;
  return (
    <div className="flex items-center gap-1 px-1.5 py-1">
      <button
        type="button"
        onClick={onToggle}
        aria-expanded={open}
        title={title}
        className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 py-0.5 text-left hover:bg-muted/60 transition-colors"
      >
        {icon}
        <span className="text-[11px] font-semibold text-foreground/90">{label}</span>
        {pathIcon}
        <code
          className="min-w-0 flex-1 truncate font-mono text-[11px] text-foreground/80"
          title={path || "No path reported"}
        >
          {path || <span className="text-muted-foreground">no path reported</span>}
        </code>
        {children}
        <DisclosureChevron open={open} />
      </button>
      <CopyButton text={path} label={copyLabel} />
    </div>
  );
}

/** Per-model usage row shared by run usage surfaces. */
export function UsageModelRow(props: {
  row: {
    model: string | null;
    input_tokens: number | null;
    output_tokens: number | null;
    cache_read_tokens: number | null;
    cost: number | null;
  };
  currency: string | null;
  unknownModelLabel: string;
}) {
  const { row, currency, unknownModelLabel } = props;
  return (
    <div className="rounded-lg bg-muted/30 px-2 py-1.5 text-[11px] flex items-center gap-2 flex-wrap">
      <span className="font-mono font-semibold">{row.model ?? unknownModelLabel}</span>
      <span className="text-muted-foreground font-mono">
        {formatTokenCount(row.input_tokens)} in / {formatTokenCount(row.output_tokens)} out
      </span>
      {row.cache_read_tokens !== null && (
        <span className="text-muted-foreground">
          · {formatTokenCount(row.cache_read_tokens)} cache hit
        </span>
      )}
      <span className="ml-auto font-mono">{formatCost(row.cost, currency) ?? "—"}</span>
    </div>
  );
}

/** Four-tile token/cost summary shared by run usage surfaces. */
export function UsageStatTiles(props: {
  totalTokens: number | null;
  totalInputTokens: number | null;
  totalOutputTokens: number | null;
  llmCallCount: number | null;
  totalCost: number | null;
  currency: string | null;
  pricingConfigured: boolean;
  costIcon: "cpu" | "coins";
}) {
  const CostIcon = props.costIcon === "cpu" ? Cpu : Coins;
  return (
    <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
      <div className="rounded-xl bg-muted/40 p-2.5 text-center">
        <div className="text-sm font-bold">{formatTokenCount(props.totalTokens)}</div>
        <div className="text-[11px] text-muted-foreground">total tokens</div>
      </div>
      <div className="rounded-xl bg-muted/40 p-2.5 text-center">
        <div className="text-sm font-bold">
          {formatTokenCount(props.totalInputTokens)}
          <span className="text-[11px] font-normal text-muted-foreground"> in</span>
        </div>
        <div className="text-[11px] text-muted-foreground">
          {formatTokenCount(props.totalOutputTokens)} out
        </div>
      </div>
      <div className="rounded-xl bg-muted/40 p-2.5 text-center">
        <div className="text-sm font-bold">{formatTokenCount(props.llmCallCount)}</div>
        <div className="text-[11px] text-muted-foreground">LLM calls</div>
      </div>
      <div className="rounded-xl bg-muted/40 p-2.5 text-center">
        <div className="text-sm font-bold flex items-center justify-center gap-1">
          <CostIcon className="size-3.5 text-primary" aria-hidden="true" />{" "}
          {formatCost(props.totalCost, props.currency) ?? "—"}
        </div>
        <div className="text-[11px] text-muted-foreground">
          {props.pricingConfigured ? "estimated cost" : "cost unavailable"}
        </div>
      </div>
    </div>
  );
}

/** One per-LLM-call usage row shared by run usage surfaces. */
export function UsageCallRow(props: {
  row: RunUsage["calls"][number];
  currency: string | null;
  showCost: boolean;
}) {
  const { row, currency, showCost } = props;
  return (
    <div className="rounded-lg bg-muted/30 px-2 py-1.5 text-[11px] flex items-center gap-2 flex-wrap">
      <span className="font-mono text-[11px] text-muted-foreground w-8 shrink-0">
        {row.seq ?? "—"}
      </span>
      <span className="font-mono font-semibold">{row.model ?? "model unknown"}</span>
      <Badge tone={row.source === "subagent" ? "purple" : "blue"}>
        {row.caller ?? (row.source === "subagent" ? "subagent" : "llm")}
      </Badge>
      {row.status && (
        <Badge tone={row.status === "completed" ? "green" : "red"}>{row.status}</Badge>
      )}
      {row.call_index !== null && (
        <span className="text-muted-foreground font-mono">call {row.call_index}</span>
      )}
      {row.latency_ms !== null && (
        <span className="text-muted-foreground font-mono">
          {Math.round(row.latency_ms / 100) / 10}s
        </span>
      )}
      <span className="text-muted-foreground font-mono ml-auto">
        {formatTokenCount(row.input_tokens)} in / {formatTokenCount(row.output_tokens)} out
        {showCost ? <> · {formatCost(row.cost, currency) ?? "—"}</> : null}
      </span>
    </div>
  );
}
