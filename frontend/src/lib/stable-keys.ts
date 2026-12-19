/**
 * React list keys that stay stable without array indexes.
 *
 * `identityOf` names an item (its id, path, content…). When several items
 * share a name, the second and later occurrences get an `#n` suffix, so
 * every key is unique within the list while remaining independent of the
 * item's position: inserting or reordering other items never renames an
 * existing one, which is what the index-as-key anti-pattern gets wrong.
 */
export function keyedList<T>(
  items: readonly T[],
  identityOf: (item: T) => string,
): Array<{ item: T; key: string }> {
  const seen = new Map<string, number>();
  return items.map((item) => {
    const base = identityOf(item);
    const occurrence = seen.get(base) ?? 0;
    seen.set(base, occurrence + 1);
    return { item, key: occurrence === 0 ? base : `${base}#${occurrence}` };
  });
}
