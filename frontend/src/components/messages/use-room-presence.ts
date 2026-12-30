"use client";

// The open room's measured presence: its member list, split roster and
// breadcrumbs, plus the per-room busy counts derived from them.
//
// Moved verbatim out of `useMessagesWorkspace`. Presence is read per room and
// settles separately from activity; a failed read records its reason per room
// instead of dressing up as an empty one.

import { type Dispatch, type SetStateAction, useCallback, useState } from "react";
import {
  type Breadcrumb,
  listRoomMembers,
  type RoomRoster,
  roomBreadcrumbs,
  roomRoster,
} from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { resolvePresence } from "./roster";
import { useRoomRead } from "./use-room-read";

/** The workspace values presence reads and writes. */
export interface RoomPresenceInput {
  /** Surface a failed breadcrumb read on the workspace's one error line. */
  setError: Dispatch<SetStateAction<string | null>>;
}

/** Read one room's split roster, using its member lists when counts are absent. */
async function readRoomRoster(name: string): Promise<RoomRoster> {
  const roster = await roomRoster(name);
  // The route can omit its counts while still listing the members. The lists
  // are the same read's membership, so they supply any count the server omitted.
  return {
    ...roster,
    direct_count: roster.direct_count || roster.direct.length,
    effective_count: roster.effective_count || roster.effective.length,
  };
}

/** Per-room presence and roster, the reads that fill them and their counts. */
export function useRoomPresence({ setError }: RoomPresenceInput) {
  /**
   * The open room's measured roster, keyed by room name.
   *
   * This is per-room because it reads the room's own membership: the
   * thread-scoped agent roster above is empty for any room the operator never
   * opened as a thread, which is why every participant used to render as
   * `unknown`. A failed read leaves the key absent and `membersError` set, so
   * the panel reports "could not read this roster" instead of "nobody is here".
   */
  const {
    byRoom: membersByRoom,
    errors: membersError,
    load: loadPresence,
    setByRoom: setMembersByRoom,
    setErrors: setMembersError,
  } = useRoomRead(listRoomMembers);

  /** The split roster settles separately from the flat presence list. */
  const {
    byRoom: rosters,
    errors: rosterErrors,
    load: loadRoster,
    setByRoom: setRosters,
    setErrors: setRosterErrors,
  } = useRoomRead(readRoomRoster);

  /** Breadcrumb chain for the open group. */
  const [crumbs, setCrumbs] = useState<Breadcrumb[]>([]);

  /** Read the room's independently settling presence, roster and breadcrumbs. */
  const loadMembers = useCallback(
    async (name: string) => {
      // Presence and the split roster are two different reads and settle
      // separately: a roster that names who is inherited can still fail while the
      // presence dots succeed.
      await loadPresence(name);
      await loadRoster(name);
      try {
        const chain = await roomBreadcrumbs(name);
        setCrumbs(chain);
      } catch (e) {
        setCrumbs([]);
        setError(errMsg(e));
      }
    },
    [loadPresence, loadRoster, setError],
  );

  /** room name -> measured busy count (working now), or absent when presence was never read. */
  const busyByRoom: Record<string, number> = {};
  for (const [name, list] of Object.entries(membersByRoom)) {
    busyByRoom[name] = list.filter((m) => resolvePresence(m.state).working).length;
  }

  /**
   * How many members of a group row are working right now.
   *
   * Read from the measured roster only. An unread or failed roster returns 0,
   * which renders as no dot — never a green one over a list nobody measured.
   */
  const groupBusyCount = (convId: string) => {
    if (!convId.startsWith("group:")) return 0;
    const room = convId.slice("group:".length);
    if (membersByRoom[room] === undefined || membersError[room]) return 0;
    return membersByRoom[room].filter((m) => resolvePresence(m.state).working).length;
  };

  return {
    membersByRoom,
    membersError,
    rosters,
    rosterErrors,
    crumbs,
    loadMembers,
    loadPresence,
    busyByRoom,
    groupBusyCount,
    setMembersByRoom,
    setMembersError,
    setRosters,
    setRosterErrors,
    setCrumbs,
  };
}

/** The values presence hands the workspace and the list model. */
export type RoomPresence = ReturnType<typeof useRoomPresence>;
