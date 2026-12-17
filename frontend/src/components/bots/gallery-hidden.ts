/**
 * The sentence `BotGallery` shows when every matching bot is hidden.
 *
 * Hiding is a view preference, not an empty roster, so the gallery may not fall
 * through to "No bots match these filters" (which blames the filters) or to a
 * bare "Showing 0 of N bots" line with no cards and no explanation. The count
 * is the number of bots the current filters matched - all of them hidden - so
 * the operator knows exactly what the eye toggle would bring back.
 */
export function hiddenOnlyMessage(matching: number, filterSummary: string): string {
  if (matching === 0) return "No bots are hidden.";
  const bots = `bot${matching === 1 ? "" : "s"}`;
  const verb = matching === 1 ? "is" : "are";
  return filterSummary
    ? `All ${matching} ${bots} matching ${filterSummary} ${verb} hidden.`
    : `All ${matching} ${bots} in this view ${verb} hidden.`;
}
