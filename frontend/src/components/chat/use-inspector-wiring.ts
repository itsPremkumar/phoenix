/**
 * Inspector and agent-workspace sheet wiring.
 *
 * Responsibility: own the one right-hand inspector surface - the tab it shows,
 * whether it is open, and the one-shot auto-open the workspace content effect
 * performs. The inspector is a column at xl and the shared Sheet below it, so
 * an automatic selection must not reveal the modal sheet by itself; the
 * decision is `inspectorSurfaceVisible` in `ChatInspector`, and this hook only
 * supplies its inputs and the transitions that change them.
 */
import { useEffect, useMemo, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { ChatMessage } from "@/types/chat";
import { collectWorkspaceContent, type WorkspaceContent } from "@/lib/workspace-sheet";
import { inspectorTabFromSearch, writeInspectorTabToUrl } from "@/components/chat/inspector-url";
import {
  inspectorSurfaceVisible,
  matchesWideInspectorLayout,
  useWideInspectorLayout,
  CHAT_INSPECTOR_TABS,
  type ChatInspectorTab,
} from "@/components/chat/ChatInspector";

export interface InspectorWiringOptions {
  /** The visible transcript: the workspace sheet's content is derived from it. */
  messages: ChatMessage[];
}

export interface InspectorWiring {
  /** Whether the inspector is open (the column, or the sheet below xl). */
  inspectorOpen: boolean;
  /** The inspector tab on screen; also the `?inspector=` part of the address. */
  activeContextTab: ChatInspectorTab;
  setActiveContextTab: Dispatch<SetStateAction<ChatInspectorTab>>;
  /** Whether either inspector surface is revealed at this width. */
  inspectorVisible: boolean;
  /** Open the agent workspace sheet on its Agent tab. */
  openWorkspace: () => void;
  /** Open the inspector on `tab` (Conversation by default). */
  openInspector: (tab?: ChatInspectorTab) => void;
  /** Toggle the inspector, or reveal an auto-selected workspace. */
  toggleInspector: () => void;
  /** One tab row, one selection: Agent reopens the workspace, others the inspector. */
  selectInspectorTab: (tab: ChatInspectorTab) => void;
  /** Close whichever inspector surface is open. */
  closeInspector: () => void;
  /** The agent workspace's collected content (files, commands, pages, artifacts). */
  workspaceContent: WorkspaceContent;
  /** Count waiting behind the toggle, or null when nothing is waiting. */
  inspectorBadge: number | null;
  /** Close the workspace sheet and the inspector surface with it. */
  closeWorkspace: () => void;
}

export function useInspectorWiring({
  messages,
}: InspectorWiringOptions): InspectorWiring {
  // Agent workspace sheet: open state plus whether the operator
  // deliberately closed it (which disables auto-open for this thread).
  const [workspaceOpen, setWorkspaceOpen] = useState(false);
  const [workspaceDismissed, setWorkspaceDismissed] = useState(false);
  // True when the content effect, not the reader, selected the workspace tab.
  // Below xl the inspector is the modal Sheet, so that selection must not open
  // it by itself - the toggle carries the count until the reader asks.
  const [workspaceAutoOpened, setWorkspaceAutoOpened] = useState(false);
  const wideInspectorLayout = useWideInspectorLayout();
  // The inspector starts open where it is a column (xl and up) and closed where
  // it is the sheet: a modal covering the chat on first paint is not an
  // "open by default" any reader asked for.
  const [inspectorOpen, setInspectorOpen] = useState(matchesWideInspectorLayout);
  // Declared before its first readers (`openWorkspace` and the URL effects):
  // the tab is part of the address (`?inspector=files`), so a reload or a
  // shared link lands on the same panel, and an unknown value resolves to the
  // default instead of selecting a retired panel.
  const [activeContextTab, setActiveContextTab] =
    useState<ChatInspectorTab>(() => {
      if (typeof window === "undefined") return "conversation";
      return (
        inspectorTabFromSearch(window.location.search, CHAT_INSPECTOR_TABS) ??
        "conversation"
      );
    });
  const inspectorVisible = inspectorSurfaceVisible({
    inspectorOpen,
    workspaceRequested: workspaceOpen,
    workspaceAutoOpened,
    isWideLayout: wideInspectorLayout,
  });
  const openWorkspace = () => {
    setWorkspaceDismissed(false);
    setInspectorOpen(false);
    setWorkspaceOpen(true);
    setActiveContextTab("agent");
    setWorkspaceAutoOpened(false);
    writeInspectorTabToUrl("agent");
  };
  const openInspector = (tab: ChatInspectorTab = "conversation") => {
    setWorkspaceDismissed(true);
    setWorkspaceOpen(false);
    setInspectorOpen(true);
    setActiveContextTab(tab);
    setWorkspaceAutoOpened(false);
    writeInspectorTabToUrl(tab);
  };
  const toggleInspector = () => {
    if (inspectorOpen) {
      setInspectorOpen(false);
      setWorkspaceOpen(false);
      setWorkspaceAutoOpened(false);
      return;
    }
    if (workspaceOpen && workspaceAutoOpened) {
      // The content effect selected the workspace but could not reveal it at
      // this width; the reader's toggle is the reveal.
      setWorkspaceAutoOpened(false);
      setInspectorOpen(true);
      return;
    }
    openInspector();
  };
  // One tab row, one selection: choosing a non-agent tab leaves the workspace
  // (and disarms its auto-reveal); choosing Agent reopens it.
  const selectInspectorTab = (tab: ChatInspectorTab) => {
    if (tab === "agent") {
      openWorkspace();
      return;
    }
    openInspector(tab);
  };
  const closeInspector = () => {
    setInspectorOpen(false);
    setWorkspaceOpen(false);
    setWorkspaceDismissed(true);
    setWorkspaceAutoOpened(false);
  };
  const workspaceContent = useMemo(
    () => collectWorkspaceContent(messages),
    [messages],
  );
  // The count the content effect left waiting behind the toggle when it could
  // not open the sheet. Null means nothing is waiting.
  const inspectorBadge =
    workspaceOpen && !inspectorVisible ? workspaceContent.total : null;
  // A first turn that produces files/commands/pages/artifacts opens
  // the sheet on its own — the product of the session deserves to be
  // seen. An explicit close wins permanently for the thread, and a
  // thread switch re-arms the behaviour for the next conversation.
  //
  // Kept as an effect, not a derivation: the auto-open is a one-shot
  // transition, not a value. It must respect the sticky dismissal, record that
  // the sheet was auto-revealed (`workspaceAutoOpened` is what `toggleInspector`
  // consults), switch the inspector off and select the Agent tab in the same
  // commit, and stay quiet while the operator already has either surface open.
  // A rendered expression can compute what to show but cannot write those four
  // interdependent states as one transition; `chat-panel-layout.test.mjs`
  // pins it.
  useEffect(() => {
    if (workspaceContent.total > 0 && !workspaceDismissed && !workspaceOpen) {
      setInspectorOpen(false);
      setWorkspaceOpen(true);
      setActiveContextTab("agent");
      setWorkspaceAutoOpened(true);
    }
  }, [workspaceContent.total, workspaceDismissed, workspaceOpen]);
  const closeWorkspace = () => {
    setWorkspaceOpen(false);
    setWorkspaceDismissed(true);
    setWorkspaceAutoOpened(false);
    // The workspace sheet's own close used to close its aside outright; the
    // one inspector surface must go with it.
    setInspectorOpen(false);
  };

  return {
    inspectorOpen,
    activeContextTab,
    setActiveContextTab,
    inspectorVisible,
    openWorkspace,
    openInspector,
    toggleInspector,
    selectInspectorTab,
    closeInspector,
    workspaceContent,
    inspectorBadge,
    closeWorkspace,
  };
}
