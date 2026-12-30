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
  type MemberPresence,
  type RoomRoster,
  roomBreadcrumbs,
  roomRoster,
} from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { resolvePresence } from "./roster";

/** The workspace values presence reads and writes. */
export interface RoomPresenceInput {
  /** Surface a failed breadcrumb read on the workspace's one error line. */
  setError: Dispatch<SetStateAction<string | null>>;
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
  const [membersByRoom, setMembersByRoom] = useState<Record<string, MemberPresence[]>>({});
  const [membersError, setMembersError] = useState<Record<string, string>>({});

  /** Per-room roster, kept apart from the flat room list. */
  const [rosters, setRosters] = useState<Record<string, RoomRoster>>({});
  const [rosterErrors, setRosterErrors] = useState<Record<string, string>>({});
  /** Breadcrumb chain for the open group. */
  const [crumbs, setCrumbs] = useState<Breadcrumb[]>([]);

  /**
   * Read one room's member presence alone.
   *
   * The list tab states who is in each group and what they are doing, and a
   * claim needs a read: `loadMembers` also pulls the split roster and the
   * breadcrumbs, which only the open room needs, so the bulk list read stays
   * on this lighter path. Failures land in `membersError`, per room — one
   * unread room must never dress up as "nobody is working".
   */
  const loadPresence = useCallback(async (name: string) => {
    try {
      const members = await listRoomMembers(name);
      setMembersByRoom((prev) => ({ ...prev, [name]: members }));
      setMembersError((prev) => {
        const next = { ...prev };
        delete next[name];
        return next;
      });
    } catch (e) {
      setMembersError((prev) => ({ ...prev, [name]: errMsg(e) }));
    }
  }, []);

  /** Re-read one room's roster. Success replaces the entry; failure records the reason. */
  const loadMembers = useCallback(
    async (name: string) => {
      // Presence and the split roster are two different reads and settle
      // separately: a roster that names who is inherited can still fail while the
      // presence dots succeed.
      await loadPresence(name);
      try {
        const roster = await roomRoster(name);
        // The roster route can omit its counts while still listing the members
        // (the transport reads an absent number as 0), which put "· 0 members"
        // in the header over rows naming two. The lists are the same read's
        // membership, so they are the count whenever the server sent none.
        const measured: RoomRoster = {
          ...roster,
          direct_count: roster.direct_count || roster.direct.length,
          effective_count: roster.effective_count || roster.effective.length,
        };
        setRosters((prev) => ({ ...prev, [name]: measured }));
        setRosterErrors((prev) => {
          const next = { ...prev };
          delete next[name];
          return next;
        });
      } catch (e) {
        setRosterErrors((prev) => ({ ...prev, [name]: errMsg(e) }));
      }
      try {
        const chain = await roomBreadcrumbs(name);
        setCrumbs(chain);
      } catch (e) {
        setCrumbs([]);
        setError(errMsg(e));
      }
    },
    [loadPresence, setError],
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
