import type React from "react";
import { pageTabIds } from "@/components/patterns";

/** Shared accessible panel frame used by section-owned tab strips. */
export function TabPanelFrame(props: {
  id?: string;
  labelledBy?: string;
  label?: string;
  active: boolean;
  className: string;
  children: React.ReactNode;
}) {
  return (
    <div
      role="tabpanel"
      id={props.id}
      aria-labelledby={props.labelledBy}
      aria-label={props.label}
      hidden={!props.active}
      className={props.className}
    >
      {props.children}
    </div>
  );
}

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
    <TabPanelFrame
      label={props.label}
      active={props.active}
      className={props.className}
    >
      {props.children}
    </TabPanelFrame>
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
  className?: string;
  children: React.ReactNode;
}) {
  const ids = pageTabIds(props.baseId, props.id);
  return (
    <TabPanelFrame
      id={ids.panel}
      labelledBy={ids.tab}
      active={props.active}
      className={props.className ?? "space-y-4 focus-visible:outline-none"}
    >
      {props.children}
    </TabPanelFrame>
  );
}
