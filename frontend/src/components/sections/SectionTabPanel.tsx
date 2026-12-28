import type React from "react";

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
