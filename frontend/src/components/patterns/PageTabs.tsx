"use client";

import * as React from "react";
import { cn } from "@/lib/utils";

export interface PageTabItem {
  id: string;
  label: string;
  /** A number is shown as-is (0 is a real count); null renders nothing. */
  count?: number | null;
  disabled?: boolean;
}

export interface PageTabsProps {
  items: PageTabItem[];
  value: string;
  onChange: (id: string) => void;
  variant?: "underline" | "segmented";
  /** Accessible name for the tablist. Required: an unnamed tablist is noise. */
  "aria-label": string;
  /** Base id for the tab/panel pairs; defaults to a generated one. */
  id?: string;
}

/**
 * The id pair for one `PageTabs` tab and the panel it drives.
 *
 * Each tab controls its own panel, so both ids derive from the strip's base id
 * and the item id. A consumer renders its active view as
 * `<div role="tabpanel" id={pageTabIds(base, active).panel}
 * aria-labelledby={pageTabIds(base, active).tab}>` and passes the same `base`
 * as the strip's `id`, so every `aria-controls` resolves to a real element.
 */
export function pageTabIds(baseId: string, tabId: string): { tab: string; panel: string } {
  return { tab: `${baseId}-tab-${tabId}`, panel: `${baseId}-panel-${tabId}` };
}

type PageTabsVariant = "underline" | "segmented";

const LIST: Record<PageTabsVariant, string> = {
  underline: "flex flex-wrap items-center gap-1 border-b border-agent-line-subtle",
  segmented:
    "inline-flex flex-wrap items-center gap-1 rounded-xl border border-agent-line-subtle bg-agent-surface-raised p-1",
};

const TAB: Record<PageTabsVariant, string> = {
  underline: "-mb-px border-b-2 px-3 py-2 text-sm font-medium",
  segmented: "rounded-lg px-3 py-1.5 text-xs font-semibold",
};

const TAB_SELECTED: Record<PageTabsVariant, string> = {
  underline: "border-agent-accent-1 text-agent-ink-primary",
  segmented: "bg-agent-surface-card text-agent-ink-primary elev-1",
};

const TAB_IDLE: Record<PageTabsVariant, string> = {
  underline:
    "border-transparent text-agent-ink-secondary hover:border-agent-line-default hover:text-agent-ink-primary",
  segmented:
    "text-agent-ink-secondary hover:bg-agent-surface-overlay hover:text-agent-ink-primary",
};

const FOCUS =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas";

/**
 * A WAI-ARIA tablist with a roving tab stop.
 *
 * The tablist owns one tab stop: the selected tab is `tabIndex={0}` and every
 * other tab is `-1`, so Tab enters the strip once and the arrow keys move
 * inside it. Arrow keys wrap, Home/End jump, disabled tabs are skipped, and
 * focus follows selection (automatic activation) because the panel is driven
 * by the same `onChange`. The consumer owns the `tabpanel`; this pattern
 * renders the tablist only.
 *
 * Every tab carries a stable id and an `aria-controls` link to the panel it
 * drives. Pass `id` to share one base with the panels (see
 * {@link pageTabIds}); without it the strip generates a base id and a panel
 * can still be named by its own `aria-label`.
 */
export function PageTabs({
  items,
  value,
  onChange,
  variant = "underline",
  "aria-label": ariaLabel,
  id,
}: PageTabsProps): React.ReactElement {
  const generatedId = React.useId();
  const baseId = id ?? generatedId;
  const tabRefs = React.useRef<Array<HTMLButtonElement | null>>([]);
  const selectedIndex = items.findIndex((item) => item.id === value);
  const initialIndex = selectedIndex === -1 ? 0 : selectedIndex;

  /** The next enabled tab from `from` in `step` direction, wrapping. */
  const nextEnabled = (from: number, step: number): number => {
    for (let offset = 1; offset <= items.length; offset += 1) {
      const candidate = (((from + step * offset) % items.length) + items.length) % items.length;
      const item = items[candidate];
      if (item && !item.disabled) return candidate;
    }
    return -1;
  };

  // A strip with no selection still needs exactly one tab stop, and that stop
  // must be a tab the keyboard can actually land on.
  const rovingIndex = items[initialIndex]?.disabled ? nextEnabled(initialIndex, 1) : initialIndex;

  const moveTo = (index: number) => {
    if (index === -1) return;
    const item = items[index];
    if (!item) return;
    tabRefs.current[index]?.focus();
    onChange(item.id);
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    switch (event.key) {
      case "ArrowRight":
        event.preventDefault();
        moveTo(nextEnabled(rovingIndex, 1));
        break;
      case "ArrowLeft":
        event.preventDefault();
        moveTo(nextEnabled(rovingIndex, -1));
        break;
      case "Home":
        event.preventDefault();
        moveTo(nextEnabled(-1, 1));
        break;
      case "End":
        event.preventDefault();
        moveTo(nextEnabled(items.length, -1));
        break;
      default:
        break;
    }
  };

  return (
    <div
      data-slot="page-tabs"
      data-variant={variant}
      role="tablist"
      aria-label={ariaLabel}
      onKeyDown={handleKeyDown}
      className={cn(LIST[variant])}
    >
      {items.map((item, index) => {
        const selected = item.id === value;
        const tabIds = pageTabIds(baseId, item.id);
        return (
          <button
            key={item.id}
            ref={(node) => {
              tabRefs.current[index] = node;
            }}
            type="button"
            role="tab"
            id={tabIds.tab}
            aria-controls={tabIds.panel}
            aria-selected={selected}
            disabled={item.disabled}
            tabIndex={index === rovingIndex ? 0 : -1}
            onClick={() => onChange(item.id)}
            className={cn(
              "inline-flex items-center gap-1.5 transition-colors dur-fast disabled:pointer-events-none disabled:opacity-50",
              FOCUS,
              TAB[variant],
              selected ? TAB_SELECTED[variant] : TAB_IDLE[variant],
            )}
          >
            {item.label}
            {typeof item.count === "number" ? (
              <span className="rounded-full bg-agent-surface-raised px-1.5 text-xs font-bold text-agent-ink-tertiary">
                {item.count}
              </span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
