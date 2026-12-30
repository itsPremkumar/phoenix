"use client";

import { useCallback, useState } from "react";
import { errMsg } from "@/lib/http";

/** Keep independently settling room reads and their errors keyed by room name. */
export function useRoomRead<T>(readRoom: (name: string) => Promise<T>) {
  const [byRoom, setByRoom] = useState<Record<string, T>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});

  const load = useCallback(
    async (name: string) => {
      try {
        const value = await readRoom(name);
        setByRoom((previous) => ({ ...previous, [name]: value }));
        setErrors((previous) => {
          const next = { ...previous };
          delete next[name];
          return next;
        });
      } catch (error) {
        setErrors((previous) => ({ ...previous, [name]: errMsg(error) }));
      }
    },
    [readRoom],
  );

  return { byRoom, errors, load, setByRoom, setErrors };
}
