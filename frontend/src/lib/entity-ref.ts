/**
 * One typed way to refer to an entity, and one way to turn it into a link.
 *
 * The workspace already has canonical URL builders in `workspace-view.ts`.
 * This layer adds the *kind* of thing being linked - an agent, a project, a
 * company, a board or a room - and an optional context (the agent, project,
 * company or room the link was opened from). Context is only ever emitted as a
 * query parameter the target view declares in `WORKSPACE_VIEW_PARAMS`, so a
 * link can never hand a filter to a section that cannot restore it.
 *
 * `feature-navigation.ts` keeps its own older `EntityRef` vocabulary for the
 * "Open in..." menus; this module is the typed layer the shared renderers use.
 */
import {
  botDetailUrl,
  workspaceViewParamsFor,
  workspaceViewUrl,
  workspaceViewUrlFor,
  type WorkspaceView,
} from "./workspace-view";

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
 * The view that owns each kind.
 *
 * An agent with an id opens the real `/bots/:name` route instead, but the Bots
 * view is the agent surface a blank id falls back to (there is no `/bots`
 * index route).
 */
const ENTITY_VIEW: Readonly<Record<EntityKind, WorkspaceView>> = {
  agent: "bots",
  project: "projects",
  company: "company",
  board: "kanban",
  room: "messages",
};

/** The query key an entity's own id occupies on its view. */
const ENTITY_PARAM: Readonly<Record<Exclude<EntityKind, "agent">, string>> = {
  project: "project",
  company: "company",
  board: "project",
  room: "room",
};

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

/**
 * Build the canonical URL for an entity.
 *
 * - `agent` opens the `/bots/:name` route (the id is encoded by
 *   `botDetailUrl`); every other kind opens its workspace view.
 * - An empty or whitespace-only id opens the owning view with no filter - it
 *   never links to some other entity named by the context.
 * - Context keys become query parameters only when the target view declares
 *   them; the entity's own id always wins over a context value for the same
 *   key.
 */
export function entityUrl(ref: EntityRef, context: EntityContext = {}): string {
  const id = ref.id.trim();
  if (id === "") return workspaceViewUrl(ENTITY_VIEW[ref.kind]);
  if (ref.kind === "agent") return botDetailUrl(ref.id);

  const view = ENTITY_VIEW[ref.kind];
  const allowed = workspaceViewParamsFor(view);
  const query: Record<string, string> = { [ENTITY_PARAM[ref.kind]]: ref.id };
  for (const key of CONTEXT_KEYS) {
    const value = context[key];
    if (value === undefined || value.trim() === "") continue;
    const param = CONTEXT_PARAM[key];
    if (!allowed.includes(param) || param in query) continue;
    query[param] = value;
  }
  return workspaceViewUrlFor(view, "/", query);
}
