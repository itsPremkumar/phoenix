import type { JSX } from "react";
import { cn } from "@/lib/utils";

/** Sizes for the avatar tile, written as whole class strings for Tailwind. */
const SIZE_CLASSES = {
  sm: "size-7 text-xs",
  md: "size-9 text-xs",
  lg: "size-12 text-sm",
} as const;

/**
 * Accent borders, one per accent token.
 *
 * The accent is decoration only (a ring around a neutral tile). It is never
 * used as a text background here: the initials stay on `agent-surface-raised`
 * with `agent-ink-primary`, a pairing that is readable in both themes, while
 * no measured contrast pair exists yet for text on an accent fill.
 */
const ACCENT_BORDER_CLASSES = [
  "border-agent-accent-1",
  "border-agent-accent-2",
  "border-agent-accent-3",
  "border-agent-accent-4",
  "border-agent-accent-5",
  "border-agent-accent-6",
  "border-agent-accent-7",
  "border-agent-accent-8",
] as const;

/** Stable per-name accent choice, so an agent keeps its colour across renders. */
function accentFor(name: string): string {
  let total = 0;
  for (const char of name) total += char.codePointAt(0) ?? 0;
  const index = Math.abs(total) % ACCENT_BORDER_CLASSES.length;
  return ACCENT_BORDER_CLASSES[index] ?? ACCENT_BORDER_CLASSES[0];
}

/**
 * Initials from up to two words; a single word falls back to its first two
 * letters, and an empty name to "?" so the tile is never blank.
 */
function initialsFor(name: string): string {
  const words = name
    .trim()
    .split(/[\s_-]+/)
    .filter(Boolean);
  const first = words[0];
  const second = words[1];
  if (first && second) return `${first.charAt(0)}${second.charAt(0)}`.toUpperCase();
  return name.trim().slice(0, 2).toUpperCase() || "?";
}

/**
 * Agent avatar tile: initials on a neutral surface, with a deterministic
 * accent ring. `label` overrides the accessible name (defaults to `name`).
 */
export function AgentAvatar(props: {
  name: string;
  label?: string;
  size?: "sm" | "md" | "lg";
  className?: string;
}): JSX.Element {
  const size = props.size ?? "md";
  const label = props.label ?? props.name;
  return (
    <span
      title={label}
      className={cn(
        "inline-flex shrink-0 items-center justify-center rounded-full border-2",
        "bg-agent-surface-raised font-semibold text-agent-ink-primary",
        SIZE_CLASSES[size],
        accentFor(props.name),
        props.className,
      )}
    >
      <span aria-hidden="true">{initialsFor(props.name)}</span>
      <span className="sr-only">{label}</span>
    </span>
  );
}
