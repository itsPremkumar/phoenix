"use client";

/**
 * The composer's model chip.
 *
 * `ModelMenu` already is the chip (a trigger with the selected model's name and
 * a portalled panel holding the catalog, the free-provider probe, the API-key
 * form and the settings link). This component owns the one piece of policy the
 * composer used to apply around it: the effective list. `models` can arrive
 * empty on a degraded catalog read, and falling back to the built-in free
 * models is what keeps the menu usable instead of an empty panel.
 *
 * Keeping the fallback here rather than in `Composer` means every surface that
 * mounts the chip gets the same list, and there is one place to change it.
 */

import React, { useMemo } from "react";
import { ModelMenu, type ModelMenuProps } from "@/components/ModelMenu";
import { BUILTIN_FREE_MODELS } from "@/lib/api";
import type { AIModel } from "@/types/chat";

export interface ComposerModelChipProps extends Omit<ModelMenuProps, "models"> {
  /** The Gateway's model list; an empty list falls back to the built-in free models. */
  models: AIModel[];
}

export function ComposerModelChip({ models, ...menu }: ComposerModelChipProps) {
  // The fallback is applied here so `ModelMenu` receives one effective list.
  const effectiveModels = useMemo(
    () => (models.length > 0 ? models : BUILTIN_FREE_MODELS),
    [models],
  );
  return <ModelMenu models={effectiveModels} {...menu} />;
}

export default ComposerModelChip;
