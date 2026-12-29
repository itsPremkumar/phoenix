/** Render primitive server values consistently while leaving structured values to callers. */
export function scalarValueText(value: unknown): string | null {
  if (value === null || value === undefined) return "not reported";
  if (typeof value === "string") return value === "" ? "(empty)" : value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  return null;
}
