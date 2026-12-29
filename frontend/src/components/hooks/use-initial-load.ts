import { useEffect } from "react";

/** Run a stable async loader when its callback identity changes. */
export function useInitialLoad(load: () => Promise<void>): void {
  useEffect(() => {
    void (async () => {
      await load();
    })();
  }, [load]);
}
