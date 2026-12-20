"use client";

// The open room's activity reads and the workspace's visibility-aware refresh
// poll.
//
// Moved verbatim out of `useMessagesWorkspace`. Presence ("who is enrolled")
// stays in its own hook; this one answers "what are they doing, and did they
// die?", plus the 10s workspace refresh that follows the window's visibility.

import { useCallback, useEffect, useState } from "react";
import { roomActivity, type RoomActivity } from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { followVisibility } from "@/lib/visibility";
import type { Selection } from "./types";

/** The workspace values the activity reads and the refresh poll depend on. */
export interface RoomActivityInput {
  /** The open conversation; activity is read for its group room. */
  sel: Selection | null;
  /** Whether live polling is on. */
  live: boolean;
}

/** Live activity for the open room, and the 10s refresh while the tab is visible. */
export function useRoomActivity({ sel, live }: RoomActivityInput) {
  /**
   * Live activity per room, kept apart from `membersByRoom` on purpose.
   * Presence says "who is enrolled"; activity says "what are they doing, and
   * did they die?". Merging them is what made a crashed agent indistinguishable
   * from a finished one, because both resolved to `idle`.
   *
   * A key that is absent means "not read yet" — which the panel renders as
   * *reading…*, never as an empty room. A failed read records its reason.
   */
  const [activityByRoom, setActivityByRoom] = useState<
    Record<string, RoomActivity>
  >({});
  const [activityError, setActivityError] = useState<Record<string, string>>(
    {},
  );
  const [activityBusy, setActivityBusy] = useState(false);


  /**
   * Re-read one room's live activity. Deliberately a **third** state alongside
   * the roster and the presence dots, because it settles separately: an older
   * Gateway has no `/activity` route at all, and that must read as "this build
   * does not have it" rather than as "nobody is working".
   */
  const loadActivity = useCallback(async (name: string) => {
    try {
      const snapshot = await roomActivity(name);
      setActivityByRoom((prev) => ({ ...prev, [name]: snapshot }));
      setActivityError((prev) => {
        const next = { ...prev };
        delete next[name];
        return next;
      });
    } catch (e) {
      setActivityError((prev) => ({ ...prev, [name]: errMsg(e) }));
    }
  }, []);

  // External sync: the open room's activity is read from the Gateway on open
  // and re-polled every 10s while the workspace is live; the poll is cleared
  // with the room, so a crash notice is at most one poll late - the same
  // latency the presence dots already have. It also pauses in a hidden tab and
  // re-reads immediately on show, so the first frame back is current.
  const activityRoom = sel?.kind === "group" ? sel.name : null;
  useEffect(() => {
    if (!activityRoom || !live) return;
    // External sync (Gateway): the read settles asynchronously, so its state
    // writes are the fetch's result, not render-derivable state.
    void loadActivity(activityRoom);
    return followVisibility(
      () => window.setInterval(() => void loadActivity(activityRoom), 10000),
      () => void loadActivity(activityRoom),
    );
  }, [activityRoom, live, loadActivity]);

  return {
    activityBusy,
    activityByRoom,
    activityError,
    activityRoom,
    loadActivity,
    setActivityBusy,
    setActivityByRoom,
    setActivityError,
  };
}

/** The values activity hands the workspace and the list model. */
export type RoomActivityApi = ReturnType<typeof useRoomActivity>;
