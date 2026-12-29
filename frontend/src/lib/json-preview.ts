/** Read a persisted payload as text without hiding serialization failures. */
export function stringifyPayload(value: unknown): string | null {
  try {
    const body = typeof value === "string" ? value : JSON.stringify(value, null, 2);
    return typeof body === "string" ? body : null;
  } catch {
    return null;
  }
}
