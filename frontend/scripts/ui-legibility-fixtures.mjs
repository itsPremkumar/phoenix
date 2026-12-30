/** Shared Gateway-shaped probe fixture for the screenshot and render tests. */
export function createLegibilityProbes({
  memoryDetail = "5 facts",
  channelDetail = "none connected",
} = {}) {
  return [
    {
      key: "gateway",
      label: "Gateway",
      blurb: "Core API answering",
      ok: true,
      detail: "online",
      ms: 4,
    },
    {
      key: "memory",
      label: "Memory",
      blurb: "Facts the agent remembers",
      ok: true,
      detail: memoryDetail,
      ms: 7,
    },
    {
      key: "skills",
      label: "Skills",
      blurb: "Toggleable abilities",
      ok: true,
      detail: "24 skills",
      ms: 5,
    },
    {
      key: "scheduled",
      label: "Scheduler",
      blurb: "Recurring background work",
      ok: true,
      detail: "0 schedules",
      ms: 6,
    },
    {
      key: "channels",
      label: "Chat channels",
      blurb: "Telegram / Slack / Discord…",
      ok: true,
      detail: channelDetail,
      ms: 9,
    },
    {
      key: "mcp",
      label: "App connections (MCP)",
      blurb: "External tool servers",
      ok: true,
      detail: "5 servers",
      ms: 8,
    },
    {
      key: "watchdog",
      label: "Safety watchdog",
      blurb: "Worker health + self-heal",
      ok: true,
      detail: "watching",
      ms: 3,
    },
    {
      key: "company",
      label: "Autonomous company",
      blurb: "Owner-scoped Company OS directory",
      ok: true,
      detail: "1 active · 1 total",
      ms: 11,
    },
  ];
}
