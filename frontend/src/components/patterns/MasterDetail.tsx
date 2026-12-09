import * as React from "react";
import { PanelLeft } from "lucide-react";
import { cn } from "@/lib/utils";

export interface MasterDetailProps {
  list: React.ReactNode;
  detail: React.ReactNode;
  empty?: React.ReactNode;
  listLabel: string;
  /** Width of the list pane in pixels on wide screens. */
  listWidth?: number;
  collapsed?: boolean;
  onToggleList?: () => void;
}

const DEFAULT_LIST_WIDTH = 320;

function hasContent(node: React.ReactNode): boolean {
  return node !== null && node !== undefined;
}

/**
 * A two-pane list/detail layout.
 *
 * Wide screens get a grid: the list at `listWidth`, the detail flexible. Narrow
 * screens get one pane at a time - the detail replaces the list as soon as a
 * detail exists, and when the list is collapsed with nothing to show the empty
 * slot stands in. `collapsed` only hides the list when `onToggleList` exists,
 * because a list with no way back is a trap; that is also why the toggle is
 * rendered here rather than left to the consumer.
 */
export function MasterDetail({
  list,
  detail,
  empty,
  listLabel,
  listWidth = DEFAULT_LIST_WIDTH,
  collapsed = false,
  onToggleList,
}: MasterDetailProps): React.ReactElement {
  const listId = React.useId();
  const showList = !(collapsed && onToggleList);
  const hasDetail = hasContent(detail);
  const hasEmpty = hasContent(empty);

  return (
    <section data-slot="master-detail" className="flex min-h-0 flex-col gap-3">
      {onToggleList ? (
        <div className="flex items-center justify-end">
          <button
            type="button"
            onClick={onToggleList}
            aria-expanded={showList}
            aria-controls={listId}
            aria-label={showList ? `Hide ${listLabel}` : `Show ${listLabel}`}
            className="inline-flex size-8 items-center justify-center rounded-lg border border-agent-line-subtle text-agent-ink-secondary transition-colors dur-fast hover:bg-agent-surface-raised hover:text-agent-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas"
          >
            <PanelLeft aria-hidden="true" className="size-4" />
          </button>
        </div>
      ) : null}
      <div
        data-slot="master-detail-body"
        className="flex min-h-0 flex-1 flex-col gap-4 lg:grid"
        style={{
          gridTemplateColumns: showList ? `${listWidth}px minmax(0, 1fr)` : "minmax(0, 1fr)",
        }}
      >
        <div
          id={listId}
          data-slot="master-detail-list"
          role="group"
          aria-label={listLabel}
          className={cn(
            "min-h-0 min-w-0 overflow-y-auto",
            showList ? "flex flex-col" : "hidden",
            hasDetail && "max-lg:hidden",
          )}
        >
          {list}
        </div>
        <div
          data-slot="master-detail-detail"
          className={cn("min-h-0 min-w-0", showList && !hasDetail && "max-lg:hidden")}
        >
          {hasDetail ? detail : hasEmpty ? empty : null}
        </div>
      </div>
    </section>
  );
}
