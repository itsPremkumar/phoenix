import { errMsg } from "@/lib/http";

/** Look up a tab's display label from the section's own tab list. */
export function sectionTabLabel<T extends string>(
  items: ReadonlyArray<{ id: T; label: string }>,
  id: T,
): string {
  return items.find((item) => item.id === id)?.label ?? id;
}

/**
 * Runs a standard "loading / error / success" read cycle.
 * Keeps the repeated setLoading-setError-try/catch/finally skeleton in one place.
 */
export async function runLoad<T>(
  setLoading: (value: boolean) => void,
  setError: (value: string | null) => void,
  work: () => Promise<T>,
  onSuccess: (value: T) => void,
  onError?: () => void,
): Promise<void> {
  setLoading(true);
  setError(null);
  try {
    onSuccess(await work());
  } catch (e) {
    onError?.();
    setError(errMsg(e));
  } finally {
    setLoading(false);
  }
}
