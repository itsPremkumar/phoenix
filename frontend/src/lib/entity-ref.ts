/**
 * One typed way to refer to an entity, and one way to turn it into a link.
 *
 * The workspace already has canonical URL builders in `workspace-view.ts`.
 * This layer adds the *kind* of thing being linked - an agent, a project, a
 * company, a board or a room - and an optional context (the agent, project,
 * company or room the link was opened from). Every URL comes from the existing
 * builder for that kind, so a renamed view or parameter cannot diverge here;
 * context is merged in afterwards and only as a query parameter the target
 * view declares in `WORKSPACE_VIEW_PARAMS`.
 *
 * `feature-navigation.ts` keeps its own older `EntityRef` vocabulary for the
 * "Open in..." menus; this module is the typed layer the shared renderers use.
 */
import {
  boardViewUrl,
  botDetailUrl,
  companyViewUrl,
  projectViewUrl,
  roomViewUrl,
  workspaceViewFromSearch,
  workspaceViewParamsFor,
  workspaceViewUrl,
} from "./workspace-view";
import { DUMMY_URL_ORIGIN } from "./dummy-url";

export type EntityKind = "agent" | "project" | "company" | "board" | "room";

export interface EntityRef {
  kind: EntityKind;
  id: string;
  label?: string;
}

export interface EntityContext {
  agent?: string;
  project?: string;
  company?: string;
  room?: string;
}

/**
 * How a context key is spelled in a URL.
 *
 * A board filters by `assignee`, which is an agent, so the key and the
 * parameter are not always the same word.
 */
const CONTEXT_PARAM: Readonly<Record<keyof EntityContext, string>> = {
  agent: "assignee",
  project: "project",
  company: "company",
  room: "room",
};

/** Stable order, so a context iterates without an untyped cast. */
const CONTEXT_KEYS: readonly (keyof EntityContext)[] = [
  "agent",
  "project",
  "company",
  "room",
];

/** Only used to parse the relative URLs the builders return. */
const URL_BASE = DUMMY_URL_ORIGIN;

/** The canonical builder for a kind - the single spelling of its URL. */
function canonicalUrl(ref: EntityRef): string {
  switch (ref.kind) {
    case "agent":
      return botDetailUrl(ref.id);
    case "project":
      return projectViewUrl(ref.id);
    case "board":
      return boardViewUrl(ref.id);
    case "company":
      return companyViewUrl(ref.id);
    case "room":
      return roomViewUrl(ref.id);
  }
}

/** Drop parameters the builder emitted with an empty value (a blank id). */
function withoutEmptyParams(url: string): string {
  const parsed = new URL(url, URL_BASE);
  for (const [key, value] of parsed.searchParams) {
    if (value.trim() === "") parsed.searchParams.delete(key);
  }
  return `${parsed.pathname}${parsed.search}`;
}

/**
 * Merge context into an already-built URL.
 *
 * The target view is read back from the URL itself, so this never re-spells
 * which view a kind owns; `workspaceViewParamsFor` then decides what survives.
 */
function withContext(url: string, context: EntityContext): string {
  const parsed = new URL(url, URL_BASE);
  const allowed = workspaceViewParamsFor(workspaceViewFromSearch(parsed.search));
  for (const key of CONTEXT_KEYS) {
    const value = context[key];
    if (value === undefined || value.trim() === "") continue;
    const param = CONTEXT_PARAM[key];
    if (!allowed.includes(param) || parsed.searchParams.has(param)) continue;
    parsed.searchParams.set(param, value);
  }
  return `${parsed.pathname}${parsed.search}`;
}

/**
 * Build the canonical URL for an entity.
 *
 * - `agent` opens the `/bots/:name` route (the id is encoded by
 *   `botDetailUrl`); every other kind opens its workspace view through its
 *   builder.
 * - An empty or whitespace-only id opens the owning view with no filter - it
 *   never links to some other entity named by the context. A blank agent
 *   falls back to the Bots view because there is no `/bots` index route.
 * - Context keys become query parameters only when the target view declares
 *   them; the entity's own id always wins over a context value for the same
 *   key.
 */
export function entityUrl(ref: EntityRef, context: EntityContext = {}): string {
  if (ref.id.trim() === "") {
    return ref.kind === "agent"
      ? workspaceViewUrl("bots")
      : withoutEmptyParams(canonicalUrl(ref));
  }
  if (ref.kind === "agent") return botDetailUrl(ref.id);
  return withContext(canonicalUrl(ref), context);
}
