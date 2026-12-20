// SubagentsSection fleet liveness.
//
// The "Running now (N)" header is a measurement, not a row count: only a row
// the server marked `liveness: "live"` is running. A stale or unknown row must
// say so with its heartbeat age instead of being counted as running, and a row
// this build cannot map at all is unknown - never assumed live.
//
// Only the fleet reads are stubbed; the component and its view logic stay real.

import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SubagentsSection } from "@/components/sections/SubagentsSection";
import type { LiveSubagent } from "@/lib/subagents";

const mocks = vi.hoisted(() => ({
  listSubagentCatalog: vi.fn(),
  fetchLiveSubagentsStrict: vi.fn(),
}));

vi.mock("@/lib/subagents", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/subagents")>();
  return {
    ...actual,
    listSubagentCatalog: mocks.listSubagentCatalog,
    fetchLiveSubagentsStrict: mocks.fetchLiveSubagentsStrict,
  };
});

/** The liveness fields the control route sends beside the core row. */
type FleetRow = LiveSubagent & {
  liveness?: "live" | "stale" | "unknown" | "settled";
  heartbeat_age_seconds?: number | null;
};

function row(overrides: Partial<FleetRow> & Pick<FleetRow, "id">): FleetRow {
  return {
    name: overrides.id,
    role: "general-purpose",
    objective: "Summarize the release notes",
    status: "running",
    parent: "",
    ...overrides,
  };
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe("SubagentsSection fleet liveness", () => {
  it("counts only live helpers and badges stale or unknown rows with their heartbeat age", async () => {
    mocks.listSubagentCatalog.mockResolvedValue([]);
    mocks.fetchLiveSubagentsStrict.mockResolvedValue([
      row({ id: "msub_live", liveness: "live", heartbeat_age_seconds: 12 }),
      // An older Gateway keeps the stored word "running"; the heartbeat says
      // it is stale, so the row may not repeat "running".
      row({ id: "msub_stale", liveness: "stale", heartbeat_age_seconds: 900 }),
      row({
        id: "msub_unknown",
        status: "stalled",
        liveness: "unknown",
        heartbeat_age_seconds: null,
      }),
      row({
        id: "msub_settled",
        status: "completed",
        liveness: "settled",
        heartbeat_age_seconds: 7200,
      }),
    ]);

    render(<SubagentsSection threadId={null} />);

    expect(await screen.findByRole("heading", { name: "Running now (1)" })).toBeInTheDocument();
    expect(screen.getByText("live · last heartbeat 12s ago")).toBeInTheDocument();
    expect(screen.getByText("stale · last heartbeat 15m ago")).toBeInTheDocument();
    expect(screen.getByText("unknown · heartbeat age not reported")).toBeInTheDocument();
    expect(screen.getByText("settled")).toBeInTheDocument();
    // Only the live row may read as running; the stale row is shown as the
    // server's own word for that pair, "stalled".
    expect(screen.getAllByText("running")).toHaveLength(1);
  });

  it("a row with no liveness fields is unknown, never counted as running", async () => {
    mocks.listSubagentCatalog.mockResolvedValue([]);
    // This is the shape today's mapper produces: the server's liveness fields
    // are dropped before the row reaches the section.
    mocks.fetchLiveSubagentsStrict.mockResolvedValue([
      row({ id: "msub_unmapped", status: "running" }),
    ]);

    render(<SubagentsSection threadId={null} />);

    expect(await screen.findByRole("heading", { name: "Running now (0)" })).toBeInTheDocument();
    expect(screen.getByText("unknown · heartbeat age not reported")).toBeInTheDocument();
  });
});
