/**
 * Pure filters the composer's model menu applies before it renders rows.
 *
 * The menu is handed the whole Gateway catalog (thousands of entries), so the
 * free/keyless view and the pinned current selection are derived here instead
 * of inline in JSX. `groupModels` stays the one definition of "free": this
 * module reuses its buckets rather than restating the flags, and treats the
 * free catalog's provider disclosure as a second piece of evidence.
 *
 * Nothing here measures health. A row in the free view is a catalog
 * classification or a provider listing, never proof that the model answers;
 * the per-provider chip remains the only health claim the menu shows.
 */

import type { AIModel } from "@/types/chat";
import type { FreeProviderHealth } from "@/lib/freeModels";
import { groupModels } from "@/lib/model-menu";

/**
 * Whether a model belongs in the free/keyless view.
 *
 * Two independent pieces of evidence count: the catalog's free classification
 * (the same buckets the menu groups by) and a free-catalog provider that lists
 * the model id. A provider's `modelIds` is a bounded prefix, so absence from it
 * proves nothing; the free flags are checked first for exactly that reason.
 */
export function isFreeModel(
  m: AIModel,
  providers: readonly FreeProviderHealth[],
): boolean {
  const groups = groupModels([m]);
  if (groups.keyless.length > 0 || groups.quota.length > 0) return true;
  const id = m.id.toLowerCase();
  return providers.some((provider) =>
    provider.modelIds.some((served) => served.toLowerCase() === id),
  );
}

/** Keep only the free/keyless view; order stays the catalog's own. */
export function freeOnlyModels(
  models: readonly AIModel[],
  providers: readonly FreeProviderHealth[],
): AIModel[] {
  return models.filter((m) => isFreeModel(m, providers));
}

/**
 * The current selection when the visible list does not contain it.
 *
 * A search or the free filter can hide the active model, and a picker that
 * silently drops the selection makes the panel lie about what is in effect.
 * The row is returned separately (not merged into the list) so the caller can
 * label it as the selection instead of pretending it matched the filter.
 */
export function hiddenSelectedModel(
  catalog: readonly AIModel[],
  visible: readonly AIModel[],
  selectedId: string,
): AIModel | null {
  if (!selectedId || selectedId === "default") return null;
  if (visible.some((m) => m.id === selectedId)) return null;
  return catalog.find((m) => m.id === selectedId) ?? null;
}
