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

import React, { useEffect, useState } from "react";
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

/** Whether the current viewport has room for the inspector column. */
export function matchesWideInspectorLayout(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return true;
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
}

export function ChatInspector({
  open,
  activeTab,
  onTabChange,
  onClose,
  panels,
}: ChatInspectorProps) {
  const wide = useWideInspectorLayout();
  if (!open) return null;

  const body = (
    <>
      <div
        role="tablist"
        aria-label="Chat inspector"
        className="grid shrink-0 grid-cols-5 gap-0.5 border-b border-agent-line-subtle bg-agent-surface-panel px-1.5 py-1"
      >
        {CHAT_INSPECTOR_TABS.map(({ id, label, Icon }) => {
          const selected = id === activeTab;
          return (
            <button
              key={id}
              type="button"
              role="tab"
              id={`chat-inspector-tab-${id}`}
              aria-selected={selected}
              onClick={() => onTabChange(id)}
              className={`flex flex-col items-center gap-0.5 rounded-lg px-1 py-1.5 text-[11px] font-medium transition-colors dur-fast ${
                selected
                  ? "bg-agent-surface-raised text-agent-ink-primary"
                  : "text-agent-ink-tertiary hover:bg-agent-surface-raised/60 hover:text-agent-ink-primary"
              }`}
            >
              <Icon className="size-3.5" aria-hidden="true" />
              <span className="truncate">{label}</span>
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
