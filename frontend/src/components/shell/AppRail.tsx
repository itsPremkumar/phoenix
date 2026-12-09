"use client";

import React, { useEffect, useId, useRef, useState } from "react";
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
  const activeGroup = VIEW_REGISTRY.find((entry) => entry.id === activeView)?.group;
  const groups = railGroups();

  const menuId = (group: RailGroup) => `${baseId}-menu-${group}`;
  const tooltipId = (group: RailGroup) => `${baseId}-tip-${group}`;

  const closeMenu = (restoreFocus: boolean) => {
    const group = openGroup;
    setOpenGroup(null);
    if (restoreFocus && group) triggerRefs.current[group]?.focus();
  };

  // Opening a group moves focus to its first item: the popover is a menu the
  // operator is already inside, not a list they have to Tab into.
  useEffect(() => {
    if (!openGroup) return;
    itemRefs.current[0]?.focus();
  }, [openGroup]);

  // A press anywhere outside the rail dismisses the open menu.
  useEffect(() => {
    if (!openGroup) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (target instanceof Node && railRef.current?.contains(target)) return;
      setOpenGroup(null);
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

  // Tabbing out of a group closes its menu; focus moving inside it does not.
  const onGroupBlur = (event: React.FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (next instanceof Node && event.currentTarget.contains(next)) return;
    setOpenGroup(null);
  };

  return (
    <nav
      ref={railRef}
      aria-label="Workspace"
      data-slot="app-rail"
      onKeyDown={onRailKeyDown}
      className={`relative flex h-full shrink-0 flex-col gap-0.5 border-r border-agent-line-subtle bg-agent-surface-panel p-1.5 ${
        collapsed ? "w-12" : "w-44"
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
              aria-label={collapsed ? group.label : undefined}
              aria-describedby={collapsed ? tooltipId(group.id) : undefined}
              aria-haspopup="menu"
              aria-expanded={expanded}
              aria-controls={expanded ? menuId(group.id) : undefined}
              aria-current={active ? "true" : undefined}
              onClick={() => setOpenGroup((current) => (current === group.id ? null : group.id))}
              onKeyDown={(event) => onTriggerKeyDown(event, group.id)}
              className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-xs font-semibold transition-colors dur-fast ${FOCUS_RING} ${
                active
                  ? "bg-agent-surface-raised text-agent-ink-primary"
                  : "text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
              }`}
            >
              <Glyph aria-hidden="true" className="size-4 shrink-0" />
              {collapsed ? null : <span className="truncate">{group.label}</span>}
            </button>

            {collapsed && (
              <span
                id={tooltipId(group.id)}
                role="tooltip"
                className="pointer-events-none absolute left-full top-1/2 z-50 ml-2 -translate-y-1/2 whitespace-nowrap rounded-md border border-agent-line-subtle bg-agent-surface-overlay px-2 py-1 text-xs text-agent-ink-primary opacity-0 elev-3 transition-opacity dur-fast group-hover:opacity-100 group-focus-within:opacity-100"
              >
                {group.label}
              </span>
            )}

            {expanded && (
              <div
                id={menuId(group.id)}
                role="menu"
                aria-label={`${group.label} views`}
                onKeyDown={(event) => onMenuKeyDown(event, group.views.length)}
                className="absolute left-full top-0 z-40 ml-1 max-h-[70vh] w-60 overflow-y-auto rounded-xl border border-agent-line-subtle bg-agent-surface-overlay p-1 elev-3"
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
                        triggerRefs.current[group.id]?.focus();
                      }}
                      className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors dur-fast ${FOCUS_RING} ${
                        current
                          ? "bg-agent-surface-raised font-semibold text-agent-ink-primary"
                          : "text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
                      }`}
                    >
                      <Icon aria-hidden="true" className="size-3.5 shrink-0" />
                      <span className="truncate">{entry.label}</span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        );
      })}
    </nav>
  );
}
