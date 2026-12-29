/** One exact `subagent_json` row with focused per-test overrides. */
export function managedSubagentRow(overrides = {}) {
  return {
    id: "msub_alpha",
    subagent_id: "msub_alpha",
    name: "worker-a",
    role: "researcher",
    objective: "Map the pricing pages",
    status: "running",
    parent_agent_id: "run-9",
    contract: {
      objective: "Map the pricing pages",
      role: "researcher",
      instructions: null,
      timeout_seconds: 120,
    },
    bot_name: "scout",
    parent_run_id: "run-9",
    state: "active",
    checkpoint: {},
    result: {},
    last_heartbeat_at: "2026-12-18T00:00:00Z",
    created_at: "2026-12-17T00:00:00Z",
    ...overrides,
  };
}
