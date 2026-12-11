"use client";

import React, { useCallback, useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  Blocks,
  Building2,
  Compass,
  FolderKanban,
  LayoutDashboard,
  Settings,
  Sparkles,
  Users,
  type LucideIcon,
} from "lucide-react";
import {
  VIEW_REGISTRY,
  railGroups,
  type RailGroup,
  type WorkspaceView,
} from "@/lib/workspace-view";
import {
  useIsomorphicLayoutEffect,
  type FloatingMenuPanel,
} from "@/lib/use-floating-menu";
import { TRIGGER_GAP, placeFloatingPanel } from "@/lib/workspace-menu-geometry";

export interface AppRailProps {
  activeView: WorkspaceView;
  onOpen: (view: WorkspaceView) => void;
  /** Icon-only rail; the group labels move into described tooltips. */
  collapsed?: boolean;
}

/**
 * One glyph per rail group.
 *
 * The group button is a disclosure for a menu, not a destination, so its
 * glyph names the group rather than borrowing a view's icon: `Home` stays a
 * compass even if `overview`'s own icon changes.
 */
const GROUP_GLYPH: Record<RailGroup, LucideIcon> = {
  home: Compass,
  agents: Sparkles,
  work: FolderKanban,
  collaborate: Users,
  knowledge: Blocks,
  company: Building2,
  platform: LayoutDashboard,
  settings: Settings,
};

/** The one focus treatment every control in the rail shares. */
const FOCUS_RING =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-panel";

/**
 * Tailwind's `md` breakpoint as the browser reports it: below 768px a 176px
 * rail column leaves the chat too little room to be usable.
 */
const NARROW_RAIL = "(max-width: 767px)";

/**
 * Tracks the rail's compact breakpoint.
 *
 * Below `md` the rail takes the same icon-only form as `collapsed`: the labels
 * move into the described tooltips and every group button stays reachable. The
 * width itself is also CSS-backed (`w-12 md:w-44`) so the column never squeezes
 * the chat before hydration; this hook switches the semantics with it.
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
 * The grouped workspace rail (Phase 2B, behind `ui.shell_v2`).
 *
 * Eight group buttons over the locked grouping in `workspace-view.ts`. Each
 * button discloses a `role="menu"` popover with that group's views; the menu
 * is a real menu: ArrowDown/ArrowUp move between items, Escape closes it and
 * returns focus to the button that opened it, and a press outside dismisses
 * it. `NavTabs` stays mounted beside this rail, so every view id is still
 * reachable even if the rail is wrong.
 *
 * Collapsed mode hides the text label but keeps it as the button's
 * `aria-label` and as an `aria-describedby` tooltip - never a native `title`,
 * which is unreachable for touch and keyboard users.
 */
export function AppRail({
  activeView,
  onOpen,
  collapsed = false,
}: AppRailProps): React.ReactElement {
  const [openGroup, setOpenGroup] = useState<RailGroup | null>(null);
  const baseId = useId();
  const railRef = useRef<HTMLElement>(null);
  const triggerRefs = useRef<Partial<Record<RailGroup, HTMLButtonElement | null>>>({});
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const panelRef = useRef<HTMLDivElement>(null);
  const [panel, setPanel] = useState<FloatingMenuPanel | null>(null);
  const narrow = useNarrowRail();
  // `collapsed` is the explicit icon-only rail; below `md` the chat keeps the
  // width and the rail takes that same form.
  const iconOnly = collapsed || narrow;
  const activeGroup = VIEW_REGISTRY.find((entry) => entry.id === activeView)?.group;
  const groups = railGroups();

  const menuId = (group: RailGroup) => `${baseId}-menu-${group}`;
  const tooltipId = (group: RailGroup) => `${baseId}-tip-${group}`;

  const closeMenu = (restoreFocus: boolean) => {
    const group = openGroup;
    setOpenGroup(null);
    setPanel(null);
    if (restoreFocus && group) triggerRefs.current[group]?.focus();
  };

  // A view change that did not come from this menu (the palette, NavTabs, or
  // another rail click) must not leave a stale group menu floating over the
  // page it just navigated to.
  useEffect(() => {
    setOpenGroup(null);
    setPanel(null);
  }, [activeView]);

  // Opening a group moves focus to its first item: the popover is a menu the
  // operator is already inside, not a list they have to Tab into.
  useEffect(() => {
    if (!openGroup) return;
    itemRefs.current[0]?.focus();
  }, [openGroup]);

  /**
   * Place the portalled menu against the viewport.
   *
   * The rail lives inside the shell's `overflow-hidden` workspace row, so an
   * in-place absolute popover is clipped there - worst for Platform, the 7th
   * of 8 buttons with 17 rows. The panel is portalled and `fixed`, and the
   * shared geometry caps its height to the measured room so a focused row can
   * always scroll into view on a short viewport.
   */
  const placeMenu = useCallback(() => {
    if (!openGroup) return;
    const trigger = triggerRefs.current[openGroup];
    const content = panelRef.current;
    if (!trigger || !content) return;
    const rect = trigger.getBoundingClientRect();
    const box = placeFloatingPanel({
      // The rail opens to the right of the button, so the horizontal anchor
      // is the trigger's right edge, not its left.
      trigger: { top: rect.top, bottom: rect.bottom, left: rect.right + TRIGGER_GAP },
      viewport: { width: window.innerWidth, height: window.innerHeight },
      naturalHeight: content.scrollHeight,
      // The panel pins its own width to `min(20rem, calc(100vw - 2rem))`; measure
      // the rendered box so the horizontal clamp agrees with the CSS instead of
      // assuming a fixed width.
      panelWidth: content.getBoundingClientRect().width,
    });
    setPanel({ top: box.top, left: box.left, maxHeight: box.maxHeight });
  }, [openGroup]);

  useIsomorphicLayoutEffect(() => {
    if (!openGroup) return;
    placeMenu();
    // A scroll inside the menu must not re-place it: the panel is fixed and
    // the browser is scrolling it to the focused row. Any other scroll moves
    // the trigger under the panel, so the panel follows it.
    const onScroll = (event: Event) => {
      const target = event.target;
      if (target instanceof Node && panelRef.current?.contains(target)) return;
      placeMenu();
    };
    window.addEventListener("resize", placeMenu);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      window.removeEventListener("resize", placeMenu);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [openGroup, placeMenu]);

  // A press anywhere outside the rail or its portalled menu dismisses it.
  useEffect(() => {
    if (!openGroup) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (
        target instanceof Node &&
        (railRef.current?.contains(target) || panelRef.current?.contains(target))
      ) {
        return;
      }
      setOpenGroup(null);
      setPanel(null);
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [openGroup]);

  const onTriggerKeyDown = (
    event: React.KeyboardEvent<HTMLButtonElement>,
    group: RailGroup,
  ) => {
    // Enter and Space already click the button; only ArrowDown needs opening.
    if (event.key !== "ArrowDown") return;
    event.preventDefault();
    setPanel(null);
    setOpenGroup(group);
  };

  const onMenuKeyDown = (
    event: React.KeyboardEvent<HTMLDivElement>,
    count: number,
  ) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const current = itemRefs.current.findIndex((item) => item === document.activeElement);
    if (current === -1) {
      itemRefs.current[0]?.focus();
      return;
    }
    const delta = event.key === "ArrowDown" ? 1 : -1;
    const next = (current + delta + count) % count;
    itemRefs.current[next]?.focus();
  };

  const onRailKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Escape" || !openGroup) return;
    event.preventDefault();
    closeMenu(true);
  };

  // Tabbing out of a group closes its menu; focus moving inside it (including
  // into the portalled panel) does not.
  const onGroupBlur = (event: React.FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (
      next instanceof Node &&
      (event.currentTarget.contains(next) || panelRef.current?.contains(next))
    ) {
      return;
    }
    setOpenGroup(null);
    setPanel(null);
  };

  return (
    <nav
      ref={railRef}
      aria-label="Workspace"
      data-slot="app-rail"
      onKeyDown={onRailKeyDown}
      className={`relative flex h-full shrink-0 flex-col gap-0.5 border-r border-agent-line-subtle bg-agent-surface-panel p-1.5 ${
        iconOnly ? "w-12" : "w-12 md:w-44"
      }`}
    >
      {groups.map((group) => {
        const Glyph = GROUP_GLYPH[group.id];
        const expanded = openGroup === group.id;
        const active = activeGroup === group.id;
        return (
          <div key={group.id} className="group relative" onBlur={onGroupBlur}>
            <button
              ref={(node) => {
                triggerRefs.current[group.id] = node;
              }}
              type="button"
              aria-label={iconOnly ? group.label : undefined}
              aria-describedby={iconOnly ? tooltipId(group.id) : undefined}
              aria-haspopup="menu"
              aria-expanded={expanded}
              aria-controls={expanded ? menuId(group.id) : undefined}
              aria-current={active ? "true" : undefined}
              onClick={() => {
                setPanel(null);
                setOpenGroup((current) => (current === group.id ? null : group.id));
              }}
              onKeyDown={(event) => onTriggerKeyDown(event, group.id)}
              className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-xs font-semibold [@media(pointer:coarse)]:min-h-11 ${
                iconOnly ? "[@media(pointer:coarse)]:min-w-11" : ""
              } ${FOCUS_RING} ${
                active
                  ? "bg-agent-surface-raised text-agent-ink-primary"
                  : "motion-safe:transition-colors motion-safe:duration-fast motion-reduce:transition-none text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
              }`}
            >
              <Glyph aria-hidden="true" className="size-4 shrink-0" />
              {iconOnly ? null : <span className="truncate">{group.label}</span>}
            </button>

            {iconOnly && (
              <span
                id={tooltipId(group.id)}
                role="tooltip"
                className="pointer-events-none absolute left-full top-1/2 z-50 ml-2 -translate-y-1/2 whitespace-nowrap rounded-md border border-agent-line-subtle bg-agent-surface-overlay px-2 py-1 text-xs text-agent-ink-primary opacity-0 elev-3 motion-safe:transition-opacity motion-safe:duration-fast motion-reduce:transition-none group-hover:opacity-100 group-focus-within:opacity-100"
              >
                {group.label}
              </span>
            )}

            {expanded &&
              createPortal(
                <div
                  ref={panelRef}
                  id={menuId(group.id)}
                  role="menu"
                  aria-label={`${group.label} views`}
                  onKeyDown={(event) => onMenuKeyDown(event, group.views.length)}
                  style={{
                    position: "fixed",
                    top: panel?.top ?? 0,
                    left: panel?.left ?? 0,
                    maxHeight: panel?.maxHeight ?? undefined,
                    // Placed in a layout effect before paint, so never seen.
                    visibility: panel ? undefined : "hidden",
                  }}
                  className="z-50 w-[min(20rem,calc(100vw-2rem))] overflow-y-auto overscroll-contain rounded-xl border border-agent-line-subtle bg-agent-surface-overlay p-1 elev-3 motion-safe:animate-in motion-safe:fade-in motion-safe:zoom-in-95 motion-safe:ease-emphasised motion-safe:[animation-duration:180ms] motion-reduce:animate-none"
                >
                  {group.views.map((viewId, index) => {
                    const entry = VIEW_REGISTRY.find((candidate) => candidate.id === viewId);
                    if (!entry) return null;
                    const Icon = entry.icon;
                    const current = viewId === activeView;
                    return (
                      <button
                        key={viewId}
                        ref={(node) => {
                          itemRefs.current[index] = node;
                        }}
                        type="button"
                        role="menuitem"
                        tabIndex={-1}
                        aria-current={current ? "page" : undefined}
                        onClick={() => {
                          onOpen(viewId);
                          setOpenGroup(null);
                          setPanel(null);
                          triggerRefs.current[group.id]?.focus();
                        }}
                        className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs [@media(pointer:coarse)]:min-h-11 ${FOCUS_RING} ${
                          current
                            ? "bg-agent-surface-raised font-semibold text-agent-ink-primary"
                            : "motion-safe:transition-colors motion-safe:duration-fast motion-reduce:transition-none text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
                        }`}
                      >
                        <Icon aria-hidden="true" className="size-3.5 shrink-0" />
                        <span className="truncate">{entry.label}</span>
                      </button>
                    );
                  })}
                </div>,
                document.body,
              )}
          </div>
        );
      })}
    </nav>
  );
}
