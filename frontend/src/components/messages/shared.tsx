"use client";

// Small pieces every Messages panel draws the same way: the hover-toolbar
// control, the initials mark and the roster headline.

import type * as React from "react";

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
      className={`p-1.5 rounded-full transition-colors dur-fast hover:bg-muted ${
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
