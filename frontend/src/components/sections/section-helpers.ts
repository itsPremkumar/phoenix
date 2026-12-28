import { errMsg } from "@/lib/http";
import { pickSectionTab } from "./section-tabs";

/** Look up a tab's display label from the section's own tab list. */
export function sectionTabLabel<T extends string>(
  items: ReadonlyArray<{ id: T; label: string }>,
  id: T,
): string {
  return items.find((item) => item.id === id)?.label ?? id;
}

/** Narrow a PageTabs selection to the section's own tab union and apply it. */
export function selectSectionTab<T extends string>(
  items: ReadonlyArray<{ id: T }>,
  id: string,
  setTab: (value: T) => void,
): void {
  const next = pickSectionTab(items, id);
  if (next) setTab(next);
}

/** Build PageTabs items, preserving tab order and attaching optional counts. */
export function buildSectionTabItems<T extends string>(
  items: ReadonlyArray<{ id: T; label: string }>,
  counts: Partial<Record<T, number | null>>,
): Array<{ id: T; label: string; count: number | null }> {
  return items.map((item) => ({ id: item.id, label: item.label, count: counts[item.id] ?? null }));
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
