import type React from "react";
import { pageTabIds } from "@/components/patterns";

/**
 * A tab panel owned by a section's own tab state.
 *
 * The tab strip (`PageTabs`) owns the tablist; the section owns the panel.
 * Inactive panels are hidden, not unmounted, so in-progress state and live
 * reads survive a tab switch.
 */
export function SectionTabPanel(props: {
  label: string;
  active: boolean;
  className: string;
  children: React.ReactNode;
}) {
  return (
    <div
      role="tabpanel"
      aria-label={props.label}
      hidden={!props.active}
      className={props.className}
    >
      {props.children}
    </div>
  );
}

/**
 * Id-linked tab panel for sections that wire PageTabs via `pageTabIds`.
 * Keeps panels mounted (hidden when inactive) so reads/state survive tab switches.
 */
export function SectionTabPanelById<T extends string>(props: {
  id: T;
  active: boolean;
  baseId: string;
  children: React.ReactNode;
}) {
  const ids = pageTabIds(props.baseId, props.id);
  return (
    <div
      role="tabpanel"
      id={ids.panel}
      aria-labelledby={ids.tab}
      hidden={!props.active}
      className="space-y-4 focus-visible:outline-none"
    >
      {props.children}
    </div>
  );
}
