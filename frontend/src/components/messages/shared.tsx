"use client";

// Small pieces every Messages panel draws the same way: the hover-toolbar
// control, the initials mark and the roster headline.

import type * as React from "react";

/**
 * The visible focus ring every interactive control in this workspace wears.
 *
 * One constant rather than a per-control guess: a keyboard user must be able to
 * see where focus is on chips, rows, tabs and composer controls alike.
 */
export const FOCUS_RING =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/60";

/** One icon-only per-message control in the floating hover toolbar. */
export function BubbleAction(props: {
  title: string;
  onClick: () => void;
  danger?: boolean;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={props.onClick}
      title={props.title}
      className={`p-1.5 rounded-full motion-safe:transition-colors motion-reduce:transition-none dur-fast hover:bg-muted [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING} ${
        props.danger
          ? "text-destructive"
          : "text-muted-foreground hover:text-foreground"
      }`}
    >
      {props.children}
    </button>
  );
}

/** The two-character mark a name collapses to: "backend-dev" -> "BD". */
export function initials(name: string): string {
  const parts = name
    .replace(/^#\s*/, "")
    .trim()
    .split(/[\s_\-.]+/)
    .filter(Boolean);
  const [first, second] = parts;
  if (!first) return "••";
  if (!second) return first.slice(0, 2).toUpperCase();
  return `${first.charAt(0)}${second.charAt(0)}`.toUpperCase();
}
