"use client";

// The context rail: one tabbed column for everything the old details pane
// carried. Members, Activity, Polls, Files and Details are separate panels with
// separate reads, so a failure in one can never blank another.
//
// Wide viewports get the column; below `lg` the same body is a focus-trapped
// Sheet (Escape closes, focus returns to the toggle that opened it).

import { useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Info, X } from "lucide-react";
import { Sheet } from "@/components/primitives/overlays/Sheet";
import { cn } from "@/lib/utils";
import {
  CONTEXT_RAIL_TABS,
  contextPanelId,
  contextTabId,
  nextTabIndex,
  type ContextTabId,
} from "./context-rail";
import { FOCUS_RING } from "./shared";
import { MembersPanel } from "./MembersPanel";
import { ActivityPanel } from "./ActivityPanel";
import { PollsPanel } from "./PollsPanel";
import { FilesPanel } from "./FilesPanel";
import { DetailsPane } from "./DetailsPane";
import type { MessagesModel } from "./useMessagesWorkspace";

export function ContextRail(props: {
  model: MessagesModel;
  /** Open the project a room is bound to; the Details tab forwards it. */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
}) {
  const { model } = props;
  const { avatarByName, railWide, sel, setShowDetails, showDetails } = model;
  const [activeTab, setActiveTab] = useState<ContextTabId>("members");
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);

  // The shell mounts the rail only for a conversation; a Phoenix Link thread
  // has no room context, exactly as the old details pane.
  if (!sel || sel.kind === "link") return null;
  if (!showDetails) return null;

  const onClose = () => setShowDetails(false);
  const selectedIndex = CONTEXT_RAIL_TABS.findIndex((tab) => tab.id === activeTab);
  // A strip with no selection still needs exactly one tab stop.
  const rovingIndex = selectedIndex === -1 ? 0 : selectedIndex;

  const onTabKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next = nextTabIndex(selectedIndex, event.key, CONTEXT_RAIL_TABS.length);
    if (next === null) return;
    event.preventDefault();
    const tab = CONTEXT_RAIL_TABS[next];
    if (!tab) return;
    setActiveTab(tab.id);
    tabRefs.current[next]?.focus();
  };

  const context = (
    <div className="flex min-h-0 flex-1 flex-col">
      <div
        role="tablist"
        aria-orientation="horizontal"
        aria-label="Room context"
        onKeyDown={onTabKeyDown}
        className="flex items-center gap-0.5 border-b border-border/60 bg-card/60 px-2 py-1.5 overflow-x-auto"
      >
        {CONTEXT_RAIL_TABS.map((tab, index) => {
          const selected = tab.id === activeTab;
          return (
            <button
              key={tab.id}
              ref={(node) => {
                tabRefs.current[index] = node;
              }}
              type="button"
              role="tab"
              id={contextTabId(tab.id)}
              aria-selected={selected}
              aria-controls={contextPanelId(tab.id)}
              tabIndex={index === rovingIndex ? 0 : -1}
              onClick={() => setActiveTab(tab.id)}
              className={cn(
                "shrink-0 rounded-md px-2 py-1 text-xs font-semibold motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11",
                FOCUS_RING,
                selected
                  ? "bg-card text-foreground shadow-sm"
                  : "text-muted-foreground hover:bg-muted/60 hover:text-foreground",
              )}
            >
              {tab.label}
            </button>
          );
        })}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        <RailPanel id="members" activeTab={activeTab} focusable>
          <MembersPanel model={model} avatars={avatarByName} />
        </RailPanel>
        <RailPanel
          id="activity"
          activeTab={activeTab}
          focusable={sel.kind === "group"}
        >
          <ActivityPanel model={model} />
        </RailPanel>
        <RailPanel
          id="polls"
          activeTab={activeTab}
          focusable={sel.kind === "group"}
        >
          <PollsPanel model={model} />
        </RailPanel>
        <RailPanel id="files" activeTab={activeTab} focusable>
          <FilesPanel model={model} />
        </RailPanel>
        <RailPanel id="details" activeTab={activeTab} focusable>
          <DetailsPane
            model={model}
            avatars={avatarByName}
            onOpenProjectDetails={props.onOpenProjectDetails}
          />
        </RailPanel>
      </div>
    </div>
  );

  if (!railWide) {
    return (
      <Sheet open onClose={onClose} side="right" title="Conversation details">
        {context}
      </Sheet>
    );
  }

  return (
    <aside
      className="flex w-72 shrink-0 flex-col min-h-0 border-l border-border bg-card/40 max-lg:absolute max-lg:inset-0 max-lg:border-l-0 max-lg:bg-card max-lg:z-30 max-lg:elev-3"
      aria-label="Conversation details"
    >
      <div className="px-3 py-2.5 border-b border-border/60 flex items-center gap-2 bg-card/60">
        <Info className="size-3.5 text-muted-foreground" aria-hidden="true" />
        <p className="text-xs font-bold flex-1">Details</p>
        <button
          type="button"
          onClick={onClose}
          className={`p-1.5 rounded-lg hover:bg-muted text-muted-foreground motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
          aria-label="Collapse details"
        >
          <X className="size-4" aria-hidden="true" />
        </button>
      </div>
      {context}
    </aside>
  );
}

/**
 * One ARIA tabpanel.
 *
 * `focusable` says whether the panel's content already holds a focusable
 * control. A panel with none is itself the tab stop (`tabIndex={0}`) so its
 * text stays reachable by keyboard; a panel with controls must not be, or Tab
 * lands on the container before the controls inside it.
 */
function RailPanel(props: {
  id: ContextTabId;
  activeTab: ContextTabId;
  focusable: boolean;
  children: ReactNode;
}) {
  return (
    <section
      role="tabpanel"
      id={contextPanelId(props.id)}
      aria-labelledby={contextTabId(props.id)}
      tabIndex={props.focusable ? undefined : 0}
      hidden={props.activeTab !== props.id}
      className="p-3 space-y-3 focus:outline-none"
    >
      {props.children}
    </section>
  );
}
