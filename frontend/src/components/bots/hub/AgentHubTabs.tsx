"use client";

import { useRef, type KeyboardEvent } from "react";

import { HUB_TABS, tabId, tabPanelId, type HubTab, type HubTabId } from "./agent-hub-sections";

/**
 * The accessible tab strip: WAI-ARIA tabs with a roving tab stop.
 *
 * One tab is in the page's tab order at a time; ArrowLeft/ArrowRight move
 * between tabs (wrapping at both ends) and Home/End jump to the first/last.
 * Selection follows focus, which is the pattern the tab panel below is driven
 * by. Each button carries the id the panel points back at, and
 * `aria-controls` the panel it opens.
 *
 * Counts are rendered only when a caller supplies a real number greater than
 * zero - a badge is a measurement, so an unread or unmeasured tab gets none.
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
  tabs?: readonly HubTab[];
}) {
  const refs = useRef<Array<HTMLButtonElement | null>>([]);
  const selectedIndex = tabs.findIndex((tab) => tab.id === value);
  const rovingIndex = selectedIndex === -1 ? 0 : selectedIndex;

  const activate = (index: number) => {
    if (tabs.length === 0) return;
    const next = ((index % tabs.length) + tabs.length) % tabs.length;
    const tab = tabs[next];
    if (!tab) return;
    onChange(tab.id);
    refs.current[next]?.focus();
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    switch (event.key) {
      case "ArrowRight":
        event.preventDefault();
        activate(rovingIndex + 1);
        break;
      case "ArrowLeft":
        event.preventDefault();
        activate(rovingIndex - 1);
        break;
      case "Home":
        event.preventDefault();
        activate(0);
        break;
      case "End":
        event.preventDefault();
        activate(tabs.length - 1);
        break;
      default:
        break;
    }
  };

  return (
    <div
      role="tablist"
      aria-label="Agent hub sections"
      onKeyDown={handleKeyDown}
      className="flex flex-wrap items-center gap-1 rounded-xl border border-border/60 bg-card p-1"
    >
      {tabs.map((tab, index) => {
        const selected = tab.id === value;
        const count = counts?.[tab.id];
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
            tabIndex={index === rovingIndex ? 0 : -1}
            onClick={() => onChange(tab.id)}
            className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors duration-fast ${
              selected
                ? "bg-muted text-foreground"
                : "text-muted-foreground hover:bg-muted/60 hover:text-foreground"
            }`}
          >
            {tab.label}
            {typeof count === "number" && count > 0 && (
              <span className="rounded-full bg-background px-1.5 text-xs font-bold text-muted-foreground">
                {count}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
