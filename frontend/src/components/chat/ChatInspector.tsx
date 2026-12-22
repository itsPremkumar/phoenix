"use client";

/**
 * The chat inspector: one right-hand surface for what the chat used to
 * scatter across a header tab row and two separate asides.
 *
 * The five tabs are the old header switcher (Conversation, Files, Tasks,
 * Knowledge, Agent). Conversation hosts the project inspector that used to be
 * its own 320px aside, and Agent hosts the workspace sheet that used to be a
 * second 400px aside. Files, Tasks and Knowledge host the same registry
 * sections the header used to swap into the main column.
 *
 * Below `xl` the inspector is the shared `Sheet` rather than a column. The old
 * asides were `hidden xl:block` / `hidden lg:block`, so at 1024 and 768 their
 * information simply disappeared; the sheet keeps every tab reachable, with
 * the focus trap and Escape handling the app's overlays already share.
 *
 * It owns no data and performs no read: every panel is passed in, so the
 * inspector can never grow a second copy of a read the chat already owns.
 * A failed read arrives as the panel's own failure state and is rendered
 * verbatim - the inspector never substitutes an empty success.
 */

import type React from "react";
import { useEffect, useRef, useState } from "react";
import {
  Brain,
  FileText,
  ListTodo,
  MessageSquare,
  SlidersHorizontal,
  type LucideIcon,
} from "lucide-react";
import { Sheet } from "@/components/primitives/overlays/Sheet";

export type ChatInspectorTab =
  | "conversation"
  | "files"
  | "tasks"
  | "knowledge"
  | "agent";

interface InspectorTab {
  id: ChatInspectorTab;
  label: string;
  Icon: LucideIcon;
}

/**
 * The tab order is the product decision, so it is declared once here rather
 * than repeated in markup: conversation first, agent workspace last.
 */
export const CHAT_INSPECTOR_TABS: readonly InspectorTab[] = [
  { id: "conversation", label: "Conversation", Icon: MessageSquare },
  { id: "files", label: "Files", Icon: FileText },
  { id: "tasks", label: "Tasks", Icon: ListTodo },
  { id: "knowledge", label: "Knowledge", Icon: Brain },
  { id: "agent", label: "Agent", Icon: SlidersHorizontal },
];

/**
 * The one breakpoint: the inspector is a column at `xl` and the modal `Sheet`
 * below it. Both the layout and the workspace auto-open read this signal, so
 * the two can never disagree about which one is on screen.
 */
export const WIDE_INSPECTOR_QUERY = "(min-width: 1280px)";

/**
 * The chat page's responsive matrix, declared once.
 *
 * The widths are the boundaries themselves, not the widths below them:
 * `drawer: 1024` means the inspector drawer exists from 1024 up to 1279, and
 * the roster sheet from 768 up to 1023.
 */
export const CHAT_LAYOUT_BREAKPOINTS = {
  /** Four columns: rail, roster, chat, inspector column. */
  wide: 1280,
  /** Inspector folds to its tabbed drawer; the roster is still a column. */
  drawer: 1024,
  /** Roster folds to its sheet; the chat is one column with bottom nav. */
  sheet: 768,
} as const;

/** Which arrangement the chat page uses at one viewport width. */
export type ChatLayout =
  | "four-column"
  | "inspector-drawer"
  | "roster-sheet"
  | "single-column";

/**
 * The layout for a viewport width.
 *
 * Pure on purpose: the shell has no DOM harness, so the four branches are
 * driven directly at the screenshot widths (1440/1024/768/390) and at each
 * boundary. A non-finite width is not a viewport, so it reads as the narrowest
 * layout rather than silently claiming a wide one.
 */
export function chatLayoutForWidth(width: number): ChatLayout {
  if (!Number.isFinite(width) || width < CHAT_LAYOUT_BREAKPOINTS.sheet) {
    return "single-column";
  }
  if (width < CHAT_LAYOUT_BREAKPOINTS.drawer) return "roster-sheet";
  if (width < CHAT_LAYOUT_BREAKPOINTS.wide) return "inspector-drawer";
  return "four-column";
}

/**
 * The tab a tablist key press moves to, or `null` when the key is not the
 * tablist's to handle.
 *
 * The tab row is horizontal and circular in practice - from the last tab,
 * Right is the first - so arrows wrap. Home/End jump to the ends. Enter and
 * Space are deliberately absent: the browser already activates a focused
 * button on them, and stealing them would fire the change twice.
 */
export function nextInspectorTabIndex(
  activeIndex: number,
  key: string,
  count: number,
): number | null {
  if (count <= 0) return null;
  const index = ((activeIndex % count) + count) % count;
  switch (key) {
    case "ArrowRight":
      return (index + 1) % count;
    case "ArrowLeft":
      return (index - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/** Whether the current viewport has room for the inspector column. */
export function matchesWideInspectorLayout(): boolean {
  if (typeof window === "undefined") return true;
  // A renderer without matchMedia still has a viewport, so the matrix answers
  // for it rather than the old blanket `true` (which claimed a column existed
  // on a phone). Browsers with matchMedia use the pinned query instead.
  if (typeof window.matchMedia !== "function") {
    return chatLayoutForWidth(window.innerWidth) === "four-column";
  }
  return window.matchMedia(WIDE_INSPECTOR_QUERY).matches;
}

/** Subscribes to {@link WIDE_INSPECTOR_QUERY} so a resize re-renders the choice. */
export function useWideInspectorLayout(): boolean {
  const [wide, setWide] = useState(matchesWideInspectorLayout);
  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const query = window.matchMedia(WIDE_INSPECTOR_QUERY);
    const update = () => setWide(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return wide;
}

/**
 * Whether the inspector surface is on screen.
 *
 * `workspaceRequested` is the legacy "agent workspace selected" flag;
 * `workspaceAutoOpened` says the content effect (not the reader) selected it.
 * Below `xl` the surface is the modal `Sheet`, which traps focus and locks
 * scroll - so an automatic selection must stay behind the toggle's badge
 * instead of opening over the composer. A reader's own selection always opens
 * it, at every width, and at `xl` the auto-open is the column it always was.
 */
export function inspectorSurfaceVisible(state: {
  inspectorOpen: boolean;
  workspaceRequested: boolean;
  workspaceAutoOpened: boolean;
  isWideLayout: boolean;
}): boolean {
  if (state.inspectorOpen) return true;
  if (!state.workspaceRequested) return false;
  return state.isWideLayout || !state.workspaceAutoOpened;
}

export interface ChatInspectorProps {
  open: boolean;
  activeTab: ChatInspectorTab;
  onTabChange: (tab: ChatInspectorTab) => void;
  onClose: () => void;
  /** One panel per tab. The record type makes a missing panel a compile error. */
  panels: Record<ChatInspectorTab, React.ReactNode>;
  /**
   * Counts waiting behind each tab, drawn as a badge.
   *
   * Only the Agent tab has a measured count today (the workspace content the
   * transcript produced); a tab with no count renders no badge rather than a
   * zero that claims an empty panel.
   */
  badges?: Partial<Record<ChatInspectorTab, number>>;
}

export function ChatInspector({
  open,
  activeTab,
  onTabChange,
  onClose,
  panels,
  badges = {},
}: ChatInspectorProps) {
  const wide = useWideInspectorLayout();
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);
  if (!open) return null;

  /**
   * Roving focus: only the selected tab is in the tab order, and the arrow
   * keys move both the selection and the focus. Selection follows focus
   * because switching a tab here is a pure render - no read, no history - so
   * the extra Enter press the manual pattern requires would buy nothing.
   */
  const onTabKeyDown = (
    event: React.KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    const next = nextInspectorTabIndex(
      index,
      event.key,
      CHAT_INSPECTOR_TABS.length,
    );
    if (next === null) return;
    event.preventDefault();
    const tab = CHAT_INSPECTOR_TABS[next];
    if (!tab) return;
    onTabChange(tab.id);
    tabRefs.current[next]?.focus();
  };

  const body = (
    <>
      <div
        role="tablist"
        aria-label="Chat inspector"
        className="sticky top-0 z-10 grid shrink-0 grid-cols-5 gap-0.5 border-b border-agent-line-subtle bg-agent-surface-panel px-1.5 py-1"
      >
        {CHAT_INSPECTOR_TABS.map(({ id, label, Icon }, index) => {
          const selected = id === activeTab;
          const badge = badges[id] ?? 0;
          return (
            <button
              key={id}
              ref={(node) => {
                tabRefs.current[index] = node;
              }}
              type="button"
              role="tab"
              id={`chat-inspector-tab-${id}`}
              aria-selected={selected}
              /* Only the rendered panel exists, so only the selected tab may
                 claim to control one; a dangling aria-controls is worse than
                 none because AT follows it into nothing. */
              aria-controls={selected ? `chat-inspector-panel-${id}` : undefined}
              aria-keyshortcuts={`Alt+${index + 1}`}
              tabIndex={selected ? 0 : -1}
              onClick={() => onTabChange(id)}
              onKeyDown={(event) => onTabKeyDown(event, index)}
              className={`relative flex flex-col items-center gap-0.5 rounded-lg px-1 py-2 text-xs font-medium motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 ${
                selected
                  ? "bg-primary/5 text-primary after:absolute after:inset-x-2 after:bottom-0.5 after:h-0.5 after:rounded-full after:bg-primary"
                  : "text-agent-ink-tertiary hover:bg-agent-surface-raised/60 hover:text-agent-ink-primary"
              }`}
            >
              <Icon className="size-3.5" aria-hidden="true" />
              <span className="flex min-w-0 items-center gap-1">
                <span className="truncate">{label}</span>
                {badge > 0 && (
                  <span
                    className="rounded-full bg-primary/15 px-1 text-[11px] font-semibold leading-none text-primary tabular-nums"
                    title={`${badge} waiting in ${label}`}
                  >
                    {badge > 99 ? "99+" : badge}
                  </span>
                )}
              </span>
            </button>
          );
        })}
      </div>
      <div
        id={`chat-inspector-panel-${activeTab}`}
        role="tabpanel"
        aria-labelledby={`chat-inspector-tab-${activeTab}`}
        data-inspector-panel={activeTab}
        /*
         * The conversation panel is the shell's pinned aside, authored for the
         * old lg column (`hidden lg:block`, fixed `w-80`). The tabpanel owns
         * the width, and below lg the sheet is the only thing on screen, so
         * the wrapper is normalised to fill it instead of disappearing.
         */
        className="min-h-0 flex-1 overflow-y-auto [&>aside]:block [&>aside]:h-full [&>aside]:w-full"
      >
        {panels[activeTab]}
      </div>
    </>
  );

  if (!wide) {
    return (
      <Sheet open={open} onClose={onClose} side="right" title="Chat inspector">
        <div className="flex h-full min-h-0 flex-col">{body}</div>
      </Sheet>
    );
  }

  return (
    <aside
      data-chat-inspector=""
      className="hidden xl:flex h-full w-[26rem] shrink-0 flex-col overflow-hidden border-l border-agent-line-subtle bg-agent-surface-canvas"
    >
      {body}
    </aside>
  );
}
