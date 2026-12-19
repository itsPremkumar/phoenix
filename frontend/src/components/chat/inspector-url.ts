/**
 * The inspector tab's half of the address bar.
 *
 * Responsibility: map `?inspector=<tab>` to a known tab and mirror a tab
 * selection back into the URL. The inspector tab is part of the address, so a
 * reload or a shared link lands on the same panel, and Back/Forward restores
 * the panel - not just the section around it.
 *
 * Writes are `replaceState`: switching a panel inside one conversation is not
 * a navigation and must not fill Back with tab changes. The rest of the query
 * (view, thread, project filters) is preserved.
 */
import {
  INSPECTOR_QUERY_PARAM,
  parseInspectorTab,
} from "@/lib/chat-experience";
import type { ChatInspectorTab } from "@/components/chat/ChatInspector";

/** The tab named by `search`, or null for an absent or retired value. */
export function inspectorTabFromSearch(
  search: string,
  tabs: readonly { id: ChatInspectorTab }[],
): ChatInspectorTab | null {
  return parseInspectorTab(
    new URLSearchParams(search).get(INSPECTOR_QUERY_PARAM),
    tabs.map((entry) => entry.id),
  );
}

/** Mirror the open inspector tab into the address, if it is not there yet. */
export function writeInspectorTabToUrl(tab: ChatInspectorTab): void {
  if (typeof window === "undefined") return;
  const params = new URLSearchParams(window.location.search);
  if (params.get(INSPECTOR_QUERY_PARAM) === tab) return;
  params.set(INSPECTOR_QUERY_PARAM, tab);
  const search = params.toString();
  window.history.replaceState(
    null,
    "",
    `${window.location.pathname}${search ? `?${search}` : ""}${window.location.hash}`,
  );
}
