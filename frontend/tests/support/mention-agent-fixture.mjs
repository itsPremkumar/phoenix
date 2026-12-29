/** Minimal complete agent row used by the mention grammar and palette tests. */
export function createMentionAgent(handle, overrides = {}) {
  return {
    handle,
    displayName: overrides.displayName ?? handle[0].toUpperCase() + handle.slice(1),
    role: overrides.role ?? "Specialist",
    department: overrides.department ?? "engineering",
    status: overrides.status ?? "active",
    avatar: overrides.avatar ?? "",
    model: overrides.model ?? null,
    capabilities: overrides.capabilities ?? [],
  };
}
