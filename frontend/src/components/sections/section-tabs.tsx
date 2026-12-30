"use client";

import type React from "react";
import { PageTabs, pageTabIds } from "@/components/patterns";
import { SectionTabPanelById } from "./SectionTabPanel";

/** Resolve a tab id from a known list, preserving the list's typed id union. */
export function pickSectionTab<T extends string>(
  items: ReadonlyArray<{ id: T }>,
  id: string,
): T | null {
  const next = items.find((item) => item.id === id);
  return next ? next.id : null;
}

/** Underline PageTabs wired to section tab panels via `pageTabIds`. */
export function SectionPageTabs<T extends string>(props: {
  baseId: string;
  ariaLabel: string;
  items: ReadonlyArray<{ id: T; label: string; count?: number | null }>;
  value: T;
  onChange: (id: string) => void;
}) {
  return (
    <PageTabs
      id={props.baseId}
      aria-label={props.ariaLabel}
      items={[...props.items]}
      value={props.value}
      onChange={props.onChange}
      variant="underline"
      getPanelId={(tabId) => pageTabIds(props.baseId, tabId).panel}
    />
  );
}

/**
 * A tab panel wired to a `PageTabs` strip via `pageTabIds`.
 * Inactive panels stay mounted but hidden so in-progress local state survives tab switches.
 */
export function SectionTabPanel<T extends string>(props: {
  id: T;
  active: boolean;
  baseId: string;
  children: React.ReactNode;
}) {
  return (
    <SectionTabPanelById
      id={props.id}
      baseId={props.baseId}
      active={props.active}
      className="space-y-4"
    >
      {props.children}
    </SectionTabPanelById>
  );
}

/** Keep a section's tab panels mounted while sharing their tab-to-panel wiring. */
export function SectionTabPanels<T extends string>(props: {
  baseId: string;
  activeId: T;
  items: ReadonlyArray<{ id: T; children: React.ReactNode }>;
}) {
  return props.items.map((item) => (
    <SectionTabPanel
      key={item.id}
      id={item.id}
      active={props.activeId === item.id}
      baseId={props.baseId}
    >
      {item.children}
    </SectionTabPanel>
  ));
}
