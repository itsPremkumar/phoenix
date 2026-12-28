import { useEffect } from "react";

/** Run a section loader on mount and whenever the loader identity changes. */
export function useSectionLoad(load: () => Promise<void>): void {
  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);
}
