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

import { useState } from "react";
import { Check, ChevronDown, Copy } from "lucide-react";
import { formatCost, formatTokenCount } from "@/lib/runs";
import { TONE_TEXT, TONE_BG, TONE_BORDER } from "@/lib/ui-catalog";
import { COPIED_FEEDBACK_MS } from "@/lib/timings";

/** Stable aliases for existing importers; the tables live in `lib/ui-catalog`. */
export const KIND_TEXT = TONE_TEXT;
export const KIND_BG = TONE_BG;
export const KIND_BORDER = TONE_BORDER;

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
        failed
          ? "text-destructive"
          : copied
            ? "text-emerald-500"
            : "text-muted-foreground"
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
export function DisclosureChevron({
  open,
  className = "",
}: {
  open: boolean;
  className?: string;
}) {
  return (
    <ChevronDown
      className={`size-3.5 shrink-0 text-muted-foreground transition-transform ${open ? "" : "-rotate-90"} ${className}`.trim()}
      aria-hidden="true"
    />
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
