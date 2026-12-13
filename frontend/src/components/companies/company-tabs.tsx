import type { ReactElement, ReactNode } from "react";

import { PageTabs } from "@/components/patterns";

/** One entry in a company tablist. A count is a real number or absent. */
export interface CompanyTab {
  id: string;
  label: string;
  /** A number renders as-is (0 is a real count); null/undefined renders nothing. */
  count?: number | null;
}

/**
 * A nested tablist inside the company hub.
 *
 * `PageTabs` owns the tablist and speaks in string ids; this wrapper keeps the
 * call sites on their own small vocabulary and forwards a count only when it
 * is a number, so "not reported" can never render as 0.
 */
export function CompanyTabs({
  label,
  tabs,
  value,
  onChange,
  variant = "segmented",
}: {
  label: string;
  tabs: ReadonlyArray<CompanyTab>;
  value: string;
  onChange: (id: string) => void;
  variant?: "underline" | "segmented";
}): ReactElement {
  return (
    <PageTabs
      aria-label={label}
      variant={variant}
      value={value}
      onChange={(id) => {
        if (tabs.some((tab) => tab.id === id)) onChange(id);
      }}
      items={tabs.map((tab) => ({
        id: tab.id,
        label: tab.label,
        ...(typeof tab.count === "number" ? { count: tab.count } : {}),
      }))}
    />
  );
}

/**
 * One nested tab panel.
 *
 * `PageTabs` emits no DOM ids, so the panel names itself with the same label
 * its tab carries. Inactive panels stay mounted and `hidden`, so a draft, an
 * expanded row or a read survives a tab switch.
 */
export function CompanyTabPanel({
  label,
  active,
  children,
}: {
  label: string;
  active: boolean;
  children: ReactNode;
}): ReactElement {
  return (
    <div role="tabpanel" aria-label={label} hidden={!active} className="min-w-0 space-y-3">
      {children}
    </div>
  );
}
