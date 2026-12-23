"use client";

import type React from "react";

/**
 * One measured counter in the bot fleet strips.
 *
 * `FleetHealthBar` and `BotLivenessStrip` used to hand-roll the same tile
 * twice, and both let the label truncate to "He…" once the window was narrow.
 * The tile owns the shared shape:
 *
 * - the label **wraps**; a clipped label is not a label,
 * - the long explanation lives in `title`, not in the visible row, so one
 *   wordy tile cannot make its whole grid row taller than its neighbours,
 * - the icon never shrinks, and the text column is allowed to (`min-w-0`).
 */
export function StatTile(props: {
  icon: React.ReactNode;
  /** The measured value, or a word ("not measured") when there is none. */
  value: React.ReactNode;
  /** The short name of the measurement. */
  label: string;
  /** The full sentence, shown on hover. */
  title?: string | undefined;
  /** Icon block classes (a tone). */
  tone?: string | undefined;
  className?: string | undefined;
}) {
  return (
    <div
      className={`min-w-0 rounded-xl border border-border/60 bg-card px-3 py-2.5 flex items-start gap-2.5 ${props.className ?? ""}`}
    >
      <div
        className={`size-8 shrink-0 rounded-lg flex items-center justify-center ${props.tone ?? "bg-muted text-foreground"}`}
      >
        {props.icon}
      </div>
      <div className="min-w-0">
        <div className="text-sm font-bold leading-none">{props.value}</div>
        <div
          className="mt-1 text-xs leading-tight text-muted-foreground"
          title={props.title}
        >
          {props.label}
        </div>
      </div>
    </div>
  );
}
