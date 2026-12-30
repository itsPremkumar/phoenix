"use client";

import {
  TAB_DISABLED,
  TAB_FOCUS,
  TabCount,
  type TabItem,
  useRovingTabList,
} from "../../primitives/Tabs";
import { HUB_TABS, type HubTabId, tabId, tabPanelId } from "./agent-hub-sections";

/**
 * One hub tab: the shared tab contract with the hub's own id union.
 *
 * `count` is a measured number or absent - 0 is a real count and null renders
 * nothing - and `disabled` keeps a tab visible but out of the keyboard order.
 */
export type AgentHubTab = TabItem & { id: HubTabId };

/**
 * The accessible tab strip: WAI-ARIA tabs with a roving tab stop.
 *
 * One tab is in the page's tab order at a time; ArrowLeft/ArrowRight move
 * between tabs (wrapping at both ends) and Home/End jump to the first/last.
 * Selection follows focus, which is the pattern the tab panel below is driven
 * by. Each button carries the id the panel points back at, and
 * `aria-controls` the panel it opens.
 *
 * The strip speaks the shared `TabItem` contract: the count pill is
 * `TabCount`, the focus ring and disabled treatment come from the primitive,
 * and a disabled tab is skipped by the keyboard instead of being selected.
 */
export function AgentHubTabs({
  value,
  onChange,
  counts,
  tabs = HUB_TABS,
}: {
  value: HubTabId;
  onChange: (id: HubTabId) => void;
  counts?: Partial<Record<HubTabId, number>>;
  tabs?: readonly AgentHubTab[];
}) {
  const {
    tabRefs: refs,
    rovingIndex,
    handleKeyDown,
  } = useRovingTabList({
    items: tabs,
    value,
    onChange,
    activateOrder: "change-then-focus",
  });

  return (
    <div
      role="tablist"
      aria-label="Agent hub sections"
      tabIndex={-1}
      onKeyDown={handleKeyDown}
      className="flex flex-wrap items-center gap-1 rounded-xl border border-border/60 bg-card p-1"
    >
      {tabs.map((tab, index) => {
        const selected = tab.id === value;
        // A caller-supplied count wins only when it is actually present; a
        // missing one falls back to the item's own count, never to 0.
        const count = counts?.[tab.id] ?? tab.count;
        return (
          <button
            key={tab.id}
            ref={(node) => {
              refs.current[index] = node;
            }}
            type="button"
            role="tab"
            id={tabId(tab.id)}
            aria-selected={selected}
            aria-controls={tabPanelId(tab.id)}
            disabled={tab.disabled}
            tabIndex={index === rovingIndex ? 0 : -1}
            title={tab.title}
            onClick={() => onChange(tab.id)}
            className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors duration-fast ${TAB_FOCUS} ${TAB_DISABLED} ${
              selected
                ? "bg-muted text-foreground"
                : "text-muted-foreground hover:bg-muted/60 hover:text-foreground"
            }`}
          >
            {tab.label}
            {typeof count === "number" ? <TabCount count={count} /> : null}
          </button>
        );
      })}
    </div>
  );
}
