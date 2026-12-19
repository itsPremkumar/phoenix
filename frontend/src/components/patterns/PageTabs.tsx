"use client";

import * as React from "react";
import { cn } from "@/lib/utils";
import { TAB_DISABLED, TAB_FOCUS, TabCount, type TabItem } from "../primitives/Tabs";

/**
 * One entry in a `PageTabs` strip: the shared tab item. A count is a real
 * number or absent - null renders nothing and is never shown as 0.
 */
export type PageTabItem = TabItem;

export interface PageTabsProps {
  items: PageTabItem[];
  value: string;
  onChange: (id: string) => void;
  variant?: "underline" | "segmented";
  /** Accessible name for the tablist. Required: an unnamed tablist is noise. */
  "aria-label": string;
  /** Base id for the tab ids; defaults to a generated one. */
  id?: string;
  /**
   * Panel id for a tab, when the consumer renders one per tab. Every tab then
   * emits `aria-controls`; without it the strip emits none, because a tab that
   * controls nothing is a dangling reference, not a relationship.
   */
  getPanelId?: (tabId: string) => string;
}

/**
 * The id pair for one `PageTabs` tab and the panel it drives.
 *
 * Each tab controls its own panel, so both ids derive from the strip's base id
 * and the item id. A consumer renders its active view as
 * `<div role="tabpanel" id={pageTabIds(base, active).panel}
 * aria-labelledby={pageTabIds(base, active).tab}>`, passes the same `base`
 * as the strip's `id`, and hands `getPanelId` the matching panel id, so every
 * `aria-controls` resolves to a real element.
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
 * Every tab carries a stable id. Pass `getPanelId` to also emit
 * `aria-controls` - only a consumer that actually renders the panels should,
 * because a reference to an element nobody renders is worse than none. See
 * {@link pageTabIds} for the id convention.
 */
export function PageTabs({
  items,
  value,
  onChange,
  variant = "underline",
  "aria-label": ariaLabel,
  id,
  getPanelId,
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
      tabIndex={-1}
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
            aria-controls={getPanelId ? getPanelId(item.id) : undefined}
            aria-selected={selected}
            disabled={item.disabled}
            tabIndex={index === rovingIndex ? 0 : -1}
            title={item.title}
            onClick={() => onChange(item.id)}
            className={cn(
              "inline-flex items-center gap-1.5 transition-colors dur-fast",
              TAB_FOCUS,
              TAB_DISABLED,
              TAB[variant],
              selected ? TAB_SELECTED[variant] : TAB_IDLE[variant],
            )}
          >
            {item.label}
            {typeof item.count === "number" ? <TabCount count={item.count} /> : null}
          </button>
        );
      })}
    </div>
  );
}
