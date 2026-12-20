/**
 * Navigation wiring: the URL is the address of the view, not a side note.
 *
 * Responsibility: seed the visible section from the URL after hydration,
 * resolve the deep-link targets a URL can carry (project, company, room,
 * assignee) into the shell's one-shot openers, and restore both on
 * Back/Forward. The section state and its URL writer stay in `ChatView`; this
 * hook owns only the effects that read the URL, so a target link and the
 * section it names can never disagree.
 */
import { useEffect, useEffectEvent } from "react";
import type { Dispatch, SetStateAction } from "react";
import {
  workspaceViewFromSearch,
  type WorkspaceView,
} from "@/lib/workspace-view";
import type { InspectorTab } from "@/lib/project-hub";
import {
  CHAT_INSPECTOR_TABS,
  type ChatInspectorTab,
} from "@/components/chat/ChatInspector";
import { inspectorTabFromSearch } from "@/components/chat/inspector-url";
import {
  isCompanyPanel,
  type CompanyPanel,
} from "@/components/chat/WorkspaceSections";

export interface NavigationWiringOptions {
  /** The section `app/page.tsx` resolved from the URL on the server, if any. */
  initialView: WorkspaceView | undefined;
  /** Switch the visible section and keep the URL in step with it. */
  applyView: (
    next: WorkspaceView,
    query: Readonly<Record<string, string>>,
    mode: "push" | "replace",
  ) => void;
  /** The inspector tab setter the Back/Forward restore writes. */
  setActiveContextTab: Dispatch<SetStateAction<ChatInspectorTab>>;
  /** One-shot target openers, reused by the URL resolver. */
  openProjectDetails: (projectId: string, tab?: InspectorTab) => void;
  openProjectBoard: (projectId: string) => void;
  openBoardAssignee: (bot: string) => void;
  openCompany: (companyId: string, panel?: CompanyPanel) => void;
  openRoomDetail: (name: string) => void;
}

/**
 * The URL-reading effects of the chat shell. Returns nothing: every value it
 * computes is consumed by an effect it owns.
 */
export function useNavigationWiring({
  initialView,
  applyView,
  setActiveContextTab,
  openProjectDetails,
  openProjectBoard,
  openBoardAssignee,
  openCompany,
  openRoomDetail,
}: NavigationWiringOptions): void {
  // A mount that did not receive `initialView` (the bot profile route) resolves
  // the URL itself — but only in an effect, which runs after hydration. Reading
  // `window` during the first render is what caused the mismatch documented
  // above, so it must never happen again on this path. The write is a
  // `replace`: seeding the view from the URL is not a navigation.
  useEffect(() => {
    if (initialView) return;
    const params = new URLSearchParams(window.location.search);
    // A deep-link target owns the initial section: `?project=`, `?company=`,
    // `?room=` and `?assignee=` are resolved by `applyUrlTargets` below, which
    // also writes the matching `?view=`. Seeding here first would rewrite the
    // URL to the bare section and destroy the target before the resolver
    // could read it.
    if (
      params.get("project") ||
      params.get("company") ||
      params.get("room") ||
      params.get("assignee")
    ) {
      return;
    }
    applyView(
      workspaceViewFromSearch(window.location.search),
      Object.fromEntries(params),
      "replace",
    );
  }, [initialView, applyView]);
  /**
   * Resolve the deep-link targets in the current URL.
   *
   * Cross-route navigation cannot use the in-memory request above: the bot
   * detail page (`/bots/[name]`) is a separate route, and the only thing that
   * survives the jump is the URL. So the parameter is folded into the *same*
   * one-shot request the shell already owns rather than into a second
   * mechanism — one place decides which project/company/room is open, and the
   * nonce/ack contract (a request left standing re-fires on every later mount)
   * is inherited instead of reimplemented.
   *
   * `?project=` opens a project's full read, `?company=` (+ `?panel=`) opens a
   * company, and `?room=` opens a message room. The parameter is deliberately
   * left in the URL, so reloading or copying the link lands on the same target
   * again — and `popstate` reuses this exact resolver, which is what makes
   * Back/Forward restore the deep-linked target and not just the section.
   */
  //
  // An effect event: it is invoked only from the two effects below (the
  // post-hydration seed and the popstate listener), and it calls the current
  // openers, so it needs no dependency list of per-render functions.
  const applyUrlTargets = useEffectEvent(() => {
    const params = new URLSearchParams(window.location.search);
    const projectId = params.get("project");
    const companyId = params.get("company");
    const room = params.get("room");
    const assignee = params.get("assignee");
    const view = params.get("view");
    if (view === "kanban") {
      // The board owns these params: a project filters the board, an assignee
      // filters to one bot's cards. Opening project DETAILS here would hijack
      // a board URL (a reload on `?view=kanban&project=X` used to land on the
      // project inspector with the board filter lost).
      if (projectId) openProjectBoard(projectId);
      else if (assignee) openBoardAssignee(assignee);
      return;
    }
    if (projectId) openProjectDetails(projectId);
    else if (companyId) openCompany(companyId, isCompanyPanel(params.get("panel")) ? params.get("panel") as CompanyPanel : undefined);
    else if (room) openRoomDetail(room);
  });
  // It runs once, after hydration, for the same reason the view seed above
  // does: reading `window` during the first render is what caused the SSR
  // mismatch documented there.
  useEffect(() => {
    applyUrlTargets();
  }, []);
  // Back/Forward now walk the section URLs `setView` writes. Re-derive both the
  // section and its deep-link target from the restored URL instead of leaving
  // the previous section on screen under the new address. Declared after
  // `activeContextTab` because it restores that tab from the URL too.
  useEffect(() => {
    const onPopState = () => {
      applyView(
        workspaceViewFromSearch(window.location.search),
        Object.fromEntries(new URLSearchParams(window.location.search)),
        "replace",
      );
      applyUrlTargets();
      // The inspector tab rides in the same URL, so Back/Forward restores the
      // panel too - not just the section around it.
      const tab = inspectorTabFromSearch(
        window.location.search,
        CHAT_INSPECTOR_TABS,
      );
      if (tab) setActiveContextTab(tab);
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, [applyView]);
}
