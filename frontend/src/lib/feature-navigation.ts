/**
 * One navigation vocabulary for every cross-feature link.
 *
 * Sections used to hand-spell `?view=...&project=...` and each view carried a
 * different set of params, so a rename silently broke a link and a reload
 * dropped the selected entity. This module is the single spelling of "open
 * entity X", built on the canonical workspace-view URL helpers.
 */

import {
  boardViewUrl,
  botDetailUrl,
  companyViewUrl,
  projectViewUrl,
  roomViewUrl,
  workspaceViewUrl,
  workspaceViewUrlFor,
  type WorkspaceView,
} from "./workspace-view"

export type EntityKind =
  | "project"
  | "board"
  | "room"
  | "company"
  | "bot"
  | "run"
  | "thread"
  | "skills"
  | "messages"

export interface EntityRef {
  kind: EntityKind
  id: string
  panel?: string
}

/** Build the canonical URL for any entity. No call site writes a URL itself. */
export function entityUrl(ref: EntityRef): string {
  switch (ref.kind) {
    case "project":
      return projectViewUrl(ref.id)
    case "board":
      return boardViewUrl(ref.id)
    case "room":
      return roomViewUrl(ref.id)
    case "company":
      return companyViewUrl(ref.id, ref.panel)
    case "bot":
      return botDetailUrl(ref.id)
    case "messages":
      return workspaceViewUrl("messages")
    case "skills":
      return workspaceViewUrl("skills")
    case "run":
      return workspaceViewUrlFor("run-inspector", "/", { run: ref.id })
    case "thread":
      return workspaceViewUrlFor("chat", "/", { thread: ref.id })
  }
}

/** View that owns each entity — used by the shell's one-shot request layer. */
export const ENTITY_VIEW: Record<EntityKind, WorkspaceView> = {
  project: "projects",
  board: "kanban",
  room: "messages",
  company: "company",
  bot: "bots",
  run: "run-inspector",
  thread: "chat",
  skills: "skills",
  messages: "messages",
}

/** Human label for the "Open in…" menus shared across sections. */
export const ENTITY_LABEL: Record<EntityKind, string> = {
  project: "Projects",
  board: "Board",
  room: "Messages",
  company: "Company",
  bot: "Bot profile",
  run: "Run inspector",
  thread: "Conversation",
  skills: "Skills",
  messages: "Messages",
}

/** Build the full "Open in…" set for an entity that has the given ids. */
export function relatedEntityLinks(ids: Partial<Record<EntityKind, string>>): EntityRef[] {
  const out: EntityRef[] = []
  for (const kind of ["project", "board", "room", "company", "bot", "run"] as const) {
    const id = ids[kind]
    if (id) out.push({ kind, id })
  }
  return out
}
