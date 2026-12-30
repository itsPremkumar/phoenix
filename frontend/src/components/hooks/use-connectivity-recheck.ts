"use client";

import { useCallback, useState } from "react";
import { errMsg } from "@/lib/http";
import { recheckConnectivity } from "@/lib/network";

/** Recheck connectivity, then refresh the displayed measurement on either outcome. */
export function useConnectivityRecheck(refresh: () => Promise<void>) {
  const [rechecking, setRechecking] = useState(false);
  const [recheckError, setRecheckError] = useState<string | null>(null);

  const reportError = useCallback((error: unknown) => setRecheckError(errMsg(error)), []);
  const runRecheck = useCallback(async () => {
    if (rechecking) return;
    setRechecking(true);
    setRecheckError(null);
    try {
      await recheckConnectivity();
      await refresh();
    } catch (error) {
      reportError(error);
      await refresh();
    } finally {
      setRechecking(false);
    }
  }, [rechecking, refresh, reportError]);

  return { rechecking, recheckError, runRecheck, reportError };
}
