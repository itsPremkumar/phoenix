"use client";

import * as React from "react";
import { cn } from "@/lib/utils";

/**
 * One tab in any strip.
 *
 * `Tabs`, `PageTabs` and `SubTabs` all speak this contract, so a tab can move
 * between them without changing shape: a count is a measured number or absent
 * (never coerced to 0), and a disabled tab stays visible but leaves the
 * keyboard order and the selection.
 */
export interface TabItem {
  id: string;
  label: string;
  /** A measured count. Omitted or null renders no pill; 0 is a real count. */
  count?: number | null;
  /** Skipped by the keyboard and not selectable. */
  disabled?: boolean;
  /** Native tooltip, for a tab whose label alone is ambiguous. */
  title?: string;
}

/**
 * The one count pill every strip renders.
 *
 * The caller decides *whether* a count is shown (only a number is); this owns
 * what it looks like, so the three strips cannot drift apart again.
 */
export function TabCount({ count }: { count: number }): React.ReactElement {
  return (
    <span
      data-slot="tab-count"
      className="rounded-full bg-agent-surface-raised px-1.5 text-xs font-bold text-agent-ink-tertiary"
    >
      {count}
    </span>
  );
}

/** One accessible tab trigger shared by the tab-strip variants. */
export function TabTrigger(props: {
  item: TabItem;
  id: string;
  panelId?: string | undefined;
  selected: boolean;
  tabIndex: number;
  className: string;
  setRef: (node: HTMLButtonElement | null) => void;
  onChange: (id: string) => void;
}): React.ReactElement {
  return (
    <button
      ref={props.setRef}
      type="button"
      role="tab"
      id={props.id}
      aria-controls={props.panelId}
      aria-selected={props.selected}
      disabled={props.item.disabled}
      tabIndex={props.tabIndex}
      title={props.item.title}
      onClick={() => props.onChange(props.item.id)}
      className={props.className}
    >
      {props.item.label}
      {typeof props.item.count === "number" ? <TabCount count={props.item.count} /> : null}
    </button>
  );
}

/** Render one tab strip's items through the common trigger contract. */
export function TabTriggerList(props: {
  items: readonly TabItem[];
  value: string;
  onChange: (id: string) => void;
  rovingIndex: number;
  tabRefs: React.MutableRefObject<Array<HTMLButtonElement | null>>;
  idFor: (item: TabItem, index: number) => string;
  panelIdFor?: ((id: string) => string) | undefined;
  classNameFor: (item: TabItem, selected: boolean) => string;
}): React.ReactElement[] {
  return props.items.map((item, index) => {
    const selected = item.id === props.value;
    return (
      <TabTrigger
        key={item.id}
        item={item}
        id={props.idFor(item, index)}
        panelId={props.panelIdFor?.(item.id)}
        selected={selected}
        tabIndex={index === props.rovingIndex ? 0 : -1}
        setRef={(node) => {
          props.tabRefs.current[index] = node;
        }}
        onChange={props.onChange}
        className={props.classNameFor(item, selected)}
      />
    );
  });
}

/** The visible focus ring shared by every tab control. */
export const TAB_FOCUS =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas";

/** The treatment of a tab that cannot be selected. */
export const TAB_DISABLED = "disabled:pointer-events-none disabled:opacity-50";

/**
 * Roving-tab-stop keyboard behavior shared by tab strips.
 *
 * Owns one tab stop: the selected tab is the roving index and every other is
 * `-1`, so Tab enters the strip once and arrow keys move inside it. Arrows
 * wrap, Home/End jump, disabled tabs are skipped, and activation follows focus
 * (automatic activation) via `onChange`. The caller owns rendering.
 */
export function useRovingTabList<T extends TabItem,>(options: {
  items: readonly T[];
  value: string;
  onChange: (id: T["id"]) => void;
  /**
   * Activation order. Default preserves focus-then-change (Tabs/PageTabs);
   * AgentHubTabs uses change-then-focus.
   */
  activateOrder?: "focus-then-change" | "change-then-focus";
}): {
  tabRefs: React.MutableRefObject<Array<HTMLButtonElement | null>>;
  rovingIndex: number;
  handleKeyDown: (event: React.KeyboardEvent<HTMLDivElement>) => void;
} {
  const { items, value, onChange, activateOrder = "focus-then-change" } = options;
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

  const activate = (index: number) => {
    if (index === -1) return;
    const item = items[index];
    if (!item) return;
    if (activateOrder === "change-then-focus") {
      onChange(item.id);
      tabRefs.current[index]?.focus();
    } else {
      tabRefs.current[index]?.focus();
      onChange(item.id);
    }
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    switch (event.key) {
      case "ArrowRight":
        event.preventDefault();
        activate(nextEnabled(rovingIndex, 1));
        break;
      case "ArrowLeft":
        event.preventDefault();
        activate(nextEnabled(rovingIndex, -1));
        break;
      case "Home":
        event.preventDefault();
        activate(nextEnabled(-1, 1));
        break;
      case "End":
        event.preventDefault();
        activate(nextEnabled(items.length, -1));
        break;
      default:
        break;
    }
  };

  return { tabRefs, rovingIndex, handleKeyDown };
}

interface TabsBaseProps {
  items: TabItem[];
  /** Id of the selected tab. When it matches nothing no tab claims selection. */
  value: string;
  onChange: (id: string) => void;
  /**
   * Panel id for a tab, when the consumer renders one per tab. Every tab then
   * emits `aria-controls`; without it the strip emits none, because a tab that
   * controls nothing is a dangling reference, not a relationship.
   */
  getPanelId?: (tabId: string) => string;
  className?: string;
}

/**
 * The tablist must have a name: either `label` (rendered as `aria-label`) or
 * `aria-labelledby` pointing at a visible heading. One of the two is required
 * by the type, because an unnamed tablist is announced as a nameless group.
 */
export type TabsProps = TabsBaseProps &
  ({ label: string; "aria-labelledby"?: string } | { label?: string; "aria-labelledby": string });

/**
 * WAI-ARIA tabs with a roving tab stop.
 *
 * The tablist owns one tab stop: the selected tab is `tabIndex={0}` and every
 * other tab is `-1`, so Tab enters the strip once and the arrow keys move
 * inside it. Arrow keys wrap, Home/End jump, disabled tabs are skipped, and
 * focus follows selection (automatic activation) because the panel is driven
 * by the same `onChange`. Every tab carries a stable id; pass `getPanelId` to
 * also emit `aria-controls`, and point the panel back with `aria-labelledby`
 * at the tab id (`${baseId}-tab-${index}`). The consumer owns the `tabpanel`.
 */
export function Tabs({
  items,
  value,
  onChange,
  getPanelId,
  label,
  "aria-labelledby": labelledBy,
  className,
}: TabsProps) {
  const baseId = React.useId();
  const { tabRefs, rovingIndex, handleKeyDown } = useRovingTabList({ items, value, onChange });

  return (
    <div
      data-slot="tabs"
      role="tablist"
      tabIndex={-1}
      aria-label={label}
      aria-labelledby={labelledBy}
      onKeyDown={handleKeyDown}
      className={cn(
        "inline-flex flex-wrap items-center gap-1 rounded-xl border border-agent-line-subtle bg-agent-surface-raised p-1",
        className,
      )}
    >
      <TabTriggerList
        items={items}
        value={value}
        onChange={onChange}
        rovingIndex={rovingIndex}
        tabRefs={tabRefs}
        idFor={(_item, index) => `${baseId}-tab-${index}`}
        panelIdFor={getPanelId}
        classNameFor={(_item, selected) =>
          cn(
            "inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors dur-fast",
            TAB_FOCUS,
            TAB_DISABLED,
            selected
              ? "bg-agent-surface-card text-agent-ink-primary"
              : "text-agent-ink-secondary hover:bg-agent-surface-overlay hover:text-agent-ink-primary",
          )
        }
      />
    </div>
  );
}
