import type * as React from "react";
import { cn } from "@/lib/utils";

export interface ToolbarProps extends React.HTMLAttributes<HTMLDivElement> {
  /** Leading controls, pinned before the content. */
  start?: React.ReactNode;
  /** Trailing controls, pushed to the far edge. */
  end?: React.ReactNode;
}

/**
 * A wrapping control row with named start/end slots.
 *
 * Deliberately not `role="toolbar"`: that role promises arrow-key navigation
 * between the controls, which this component does not implement. A plain
 * group that wraps is honest about what it is; the role can be added when the
 * keyboard model exists.
 */
export function Toolbar({ start, end, className, children, ...rest }: ToolbarProps) {
  return (
    <div
      data-slot="toolbar"
      className={cn("flex flex-wrap items-center gap-2", className)}
      {...rest}
    >
      {start !== undefined && start !== null ? (
        <div data-slot="toolbar-start" className="flex flex-wrap items-center gap-2">
          {start}
        </div>
      ) : null}
      {children !== undefined && children !== null ? (
        <div
          data-slot="toolbar-content"
          className="flex min-w-0 flex-1 flex-wrap items-center gap-2"
        >
          {children}
        </div>
      ) : null}
      {end !== undefined && end !== null ? (
        <div data-slot="toolbar-end" className="ml-auto flex flex-wrap items-center gap-2">
          {end}
        </div>
      ) : null}
    </div>
  );
}
