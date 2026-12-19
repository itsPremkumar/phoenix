"use client";

import type React from "react";
import { useEffect, useRef, useState } from "react";
import { ChevronsLeft, ChevronsRight, type LucideIcon } from "lucide-react";
import {
  VIEW_REGISTRY,
  railGroups,
  type WorkspaceView,
} from "@/lib/workspace-view";

export interface AppRailProps {
  activeView: WorkspaceView;
  onOpen: (view: WorkspaceView) => void;
  /** Icon-only rail; labels move into described tooltips. */
  collapsed?: boolean;
  /** Measured counts shown as pills on their rows (bots, projects). */
  badge?: Partial<Record<WorkspaceView, number>>;
  /** Pinned at the rail foot (compact vitals). Hidden in icon-only form. */
  footer?: React.ReactNode;
  /**
   * Collapse/expand the labelled rail. Omitted means the rail has no toggle
   * (it still collapses by itself below `md`).
   */
  onToggleCollapse?: () => void;
}

/** The one focus treatment every control in the rail shares. */
const FOCUS_RING =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-panel";

/**
 * Tailwind's `md` breakpoint as the browser reports it: below 768px a 176px
 * rail column leaves the content too little room to be usable.
 */
const NARROW_RAIL = "(max-width: 767px)";

/**
 * Tracks the rail's compact breakpoint.
 *
 * Below `md` the rail takes the same icon-only form as `collapsed`: the
 * labels move into the described tooltips and every view stays reachable.
 * The width itself is also CSS-backed (`w-12 md:w-44`) so the column never
 * squeezes the content before hydration; this hook switches the semantics
 * with it.
 */
function useNarrowRail(): boolean {
  const [narrow, setNarrow] = useState(false);
  useEffect(() => {
    const query = window.matchMedia(NARROW_RAIL);
    const update = () => setNarrow(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return narrow;
}

/**
 * The grouped workspace rail: every view visible in one scrollable column,
 * grouped under the locked headings from `workspace-view.ts`.
 *
 * Flat beats popover here: with everything on screen there is no menu to
 * open, hunt through, or lose — ArrowUp/ArrowDown move between rows,
 * Escape is not needed, and the active view scrolls into view when the
 * view changes from anywhere else (the palette, a deep link). Icon-only
 * form keeps each row's label as its accessible name plus a described
 * tooltip, never a native `title`.
 */
export function AppRail({
  activeView,
  onOpen,
  collapsed = false,
  badge,
  footer,
  onToggleCollapse,
}: AppRailProps): React.ReactElement {
  const railRef = useRef<HTMLElement>(null);
  const itemRefs = useRef<Partial<Record<WorkspaceView, HTMLButtonElement | null>>>({});
  const narrow = useNarrowRail();
  // `collapsed` is the explicit icon-only rail; below `md` the content keeps
  // the width and the rail takes that same form.
  const iconOnly = collapsed || narrow;
  const groups = railGroups();

  // Keep the active row visible when navigation happens somewhere else.
  useEffect(() => {
    itemRefs.current[activeView]?.scrollIntoView({ block: "nearest" });
  }, [activeView]);

  const onRailKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    if (!railRef.current) return;
    const items = [...railRef.current.querySelectorAll<HTMLButtonElement>("[data-rail-item]")];
    if (items.length === 0) return;
    event.preventDefault();
    const active = document.activeElement instanceof HTMLButtonElement ? document.activeElement : null;
    const current = active ? items.indexOf(active) : -1;
    const next =
      current === -1
        ? 0
        : (current + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
    items[next]?.focus();
  };

  return (
    <nav
      ref={railRef}
      aria-label="Workspace"
      data-slot="app-rail"
      className={`relative flex h-full shrink-0 flex-col border-r border-agent-line-subtle bg-agent-surface-panel p-1.5 ${
        iconOnly ? "w-12" : "w-12 md:w-44"
      }`}
    >
      {/* The collapse control. Below `md` the rail is icon-only by itself, so
          the toggle is pointless there and stays hidden. */}
      {onToggleCollapse && !narrow && (
        <button
          type="button"
          onClick={onToggleCollapse}
          aria-label={collapsed ? "Expand the navigation" : "Collapse the navigation"}
          aria-expanded={!collapsed}
          className={`mb-1 flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs font-semibold text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary motion-safe:transition-colors motion-safe:duration-fast motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 ${FOCUS_RING} ${
            iconOnly ? "[@media(pointer:coarse)]:min-w-11" : ""
          }`}
        >
          {collapsed ? (
            <ChevronsRight aria-hidden="true" className="size-4 shrink-0" />
          ) : (
            <>
              <ChevronsLeft aria-hidden="true" className="size-4 shrink-0" />
              <span className="truncate">Collapse</span>
            </>
          )}
        </button>
      )}

      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto">
        {groups.map((group) => (
          <div key={group.id}>
            {iconOnly ? null : (
              <p className="px-2 pt-1.5 pb-1 text-[11px] font-bold uppercase tracking-wider text-agent-ink-secondary">
                {group.label}
              </p>
            )}
            <div className="space-y-0.5">
              {group.views.map((viewId) => {
                const entry = VIEW_REGISTRY.find((candidate) => candidate.id === viewId);
                if (!entry) return null;
                const Icon: LucideIcon = entry.icon;
                const current = viewId === activeView;
                const count = badge?.[viewId];
                const hasBadge = typeof count === "number" && count > 0;
                return (
                  <div key={viewId} className="group relative">
                    <button
                      ref={(node) => {
                        itemRefs.current[viewId] = node;
                      }}
                      type="button"
                      data-rail-item={viewId}
                      aria-label={iconOnly ? entry.label : undefined}
                      aria-describedby={iconOnly ? `rail-tip-${viewId}` : undefined}
                      aria-current={current ? "page" : undefined}
                      onClick={() => onOpen(viewId)}
                      onKeyDown={onRailKeyDown}
                      className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs [@media(pointer:coarse)]:min-h-11 ${
                        iconOnly ? "[@media(pointer:coarse)]:min-w-11" : ""
                      } ${FOCUS_RING} ${
                        current
                          ? "bg-agent-surface-raised font-semibold text-agent-ink-primary"
                          : "motion-safe:transition-colors motion-safe:duration-fast motion-reduce:transition-none text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
                      }`}
                    >
                      <Icon aria-hidden="true" className="size-3.5 shrink-0" />
                      {iconOnly ? null : <span className="truncate">{entry.label}</span>}
                      {hasBadge && !iconOnly ? (
                        <span className="ml-auto shrink-0 rounded-full bg-agent-surface-raised px-1.5 py-0.5 text-[11px] font-bold tabular-nums text-agent-ink-secondary">
                          {count}
                        </span>
                      ) : null}
                      {hasBadge && iconOnly ? (
                        <span
                          aria-hidden="true"
                          className="absolute right-1 top-1 size-1.5 rounded-full bg-primary"
                        />
                      ) : null}
                    </button>

                    {iconOnly && (
                      <span
                        id={`rail-tip-${viewId}`}
                        role="tooltip"
                        className="pointer-events-none absolute left-full top-1/2 z-50 ml-2 -translate-y-1/2 whitespace-nowrap rounded-md border border-agent-line-subtle bg-agent-surface-overlay px-2 py-1 text-xs text-agent-ink-primary opacity-0 elev-3 motion-safe:transition-opacity motion-safe:duration-fast motion-reduce:transition-none group-hover:opacity-100 group-focus-within:opacity-100"
                      >
                        {entry.label}
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        ))}
      </div>

      {footer && !iconOnly ? (
        // `overflow-hidden`: a footer wider than the rail must truncate, not
        // paint over the page content beside it.
        <div className="mt-auto w-full min-w-0 shrink-0 overflow-hidden border-t border-agent-line-subtle pt-2">
          {footer}
        </div>
      ) : null}
    </nav>
  );
}
