import { asList, get, pick } from "./http";

export interface GroupRoom {
  name: string;
  members: string[];
  status: string;
  /** Room orchestration mode, when the Gateway reports it. */
  mode?: string | undefined;
  /** The room's moderator, when it has one. */
  moderator?: string | undefined;
}

/** Read the shared group-room list used by chat and team operations. */
export async function listGroupRooms(): Promise<GroupRoom[]> {
  const body = await get<unknown>("/groups");
  return asList(body, ["rooms", "groups", "data"]).map((room) => ({
    name: String(pick(room, ["name"], "")),
    members: Array.isArray(room["members"]) ? (room["members"] as string[]) : [],
    status: String(pick(room, ["status", "state"], "")),
    mode: typeof room["mode"] === "string" ? room["mode"] : undefined,
    moderator: typeof room["moderator"] === "string" ? room["moderator"] : undefined,
  }));
}
