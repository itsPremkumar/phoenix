import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { TeamOpsSection } from "@/components/sections/TeamOpsSection";
import { ApiError } from "@/lib/http";
import type { KillSwitchState, WorkerFleet } from "@/lib/teamops";

/**
 * Render-level regressions for the swarm blackboard honesty entries TRU4-2 and
 * TRU4-4.
 *
 * Only transport is stubbed. The Team Ops read helpers are replaced at their
 * lib boundary (the same shape as teamops-render.test.tsx); the two blackboard
 * helpers under test - swarmMessages and publishSwarmMessage - stay real and
 * are fed through a stubbed lib/http, so a row is rendered exactly as the
 * client maps the server's own JSON. The section, the swarm panel, the row
 * projection and the composer are the real ones.
 */

const mocks = vi.hoisted(() => ({
  // teamops transport reads the section performs on mount
  listGroups: vi.fn(),
  listWorkers: vi.fn(),
  listSwarms: vi.fn(),
  listJobs: vi.fn(),
  executiveDigest: vi.fn(),
  companyKpis: vi.fn(),
  orgChart: vi.fn(),
  fleetHealth: vi.fn(),
  killSwitchState: vi.fn(),
  orgEvents: vi.fn(),
  // the blackboard's actual wire transport, behind the real client helpers
  get: vi.fn(),
  send: vi.fn(),
}));

vi.mock("@/lib/teamops", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/teamops")>();
  return {
    ...actual,
    listGroups: mocks.listGroups,
    listWorkers: mocks.listWorkers,
    listSwarms: mocks.listSwarms,
    listJobs: mocks.listJobs,
    executiveDigest: mocks.executiveDigest,
    companyKpis: mocks.companyKpis,
    orgChart: mocks.orgChart,
    fleetHealth: mocks.fleetHealth,
    killSwitchState: mocks.killSwitchState,
    orgEvents: mocks.orgEvents,
  };
});

vi.mock("@/lib/http", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/http")>();
  return { ...actual, get: mocks.get, send: mocks.send };
});

const SWARM_ID = "swm-1";

const OFF_STOP: KillSwitchState = {
  active: false,
  detail: "{}",
  reason: null,
  paused_count: 0,
};

/** One dispatchable worker, so the blackboard composer has a bot to post as. */
const FLEET: WorkerFleet = {
  workers: [
    {
      id: "bot-1",
      name: "Architect",
      role: "architect",
      state: "active",
      liveness: "online",
      lastHeartbeatAt: null,
      secondsSinceHeartbeat: 12,
      dispatchable: true,
      pausedReason: null,
    },
  ],
  summary: {
    reported: 1,
    onlineHeartbeat: 1,
    staleHeartbeat: 0,
    livenessUnknown: 0,
    limit: 500,
    truncated: false,
  },
  staleAfterSeconds: 300,
};

/**
 * One blackboard row exactly as `message_json` projects an agent message
 * (`GET|POST /api/swarms/{swarm_id}/messages`, workforce.rs): identity is `id`,
 * the sender `from_bot`, the recipient `to_bot`, ordering `created_at`. The row
 * carries no `message_id`, `sequence`, `task_id` or `trust` - the names the
 * client used to read, which rendered a blank sender, the literal "#undefined"
 * and React keys that were all `undefined`.
 */
function serverMessage(overrides: Record<string, unknown>): Record<string, unknown> {
  return {
    id: "msg-1",
    swarm_id: SWARM_ID,
    topic: "general",
    from_bot: "architect",
    to_bot: "coder",
    kind: "message",
    content: "…",
    payload: {},
    correlation_id: null,
    status: "unread",
    read_at: null,
    acked_at: null,
    created_at: "2026-10-01T09:00:00+00:00",
    ...overrides,
  };
}

/** The rows the next blackboard read will return; tests rewrite this. */
let boardRows: Array<Record<string, unknown>> = [];

function renderSection() {
  return render(<TeamOpsSection threadId={null} mcpTasksAvailable={null} />);
}

/** Mount the section, open the Swarms tab and its blackboard. */
async function openBlackboard() {
  const user = userEvent.setup();
  renderSection();
  await user.click(await screen.findByRole("tab", { name: /^Swarms/ }));
  await screen.findByText("Coordinate the release");
  await user.click(screen.getByRole("button", { name: "Blackboard" }));
  return user;
}

beforeEach(() => {
  vi.clearAllMocks();
  boardRows = [
    serverMessage({ id: "msg-a", from_bot: "architect", to_bot: "coder", content: "Alpha note" }),
    serverMessage({ id: "msg-b", from_bot: "reviewer", to_bot: null, content: "Beta note" }),
  ];
  mocks.listGroups.mockResolvedValue([]);
  mocks.listWorkers.mockResolvedValue(FLEET);
  mocks.listSwarms.mockResolvedValue([
    { id: SWARM_ID, objective: "Coordinate the release", status: "paused" },
  ]);
  mocks.listJobs.mockResolvedValue([]);
  mocks.executiveDigest.mockResolvedValue("");
  mocks.companyKpis.mockResolvedValue([]);
  mocks.orgChart.mockResolvedValue({ data: [] });
  mocks.fleetHealth.mockResolvedValue(null);
  mocks.killSwitchState.mockResolvedValue(OFF_STOP);
  mocks.orgEvents.mockResolvedValue([]);
  mocks.get.mockImplementation(async (path: string) => {
    if (path === `/swarms/${SWARM_ID}/messages`) return { data: boardRows };
    throw new Error(`unexpected GET ${path}`);
  });
  mocks.send.mockImplementation(async () => ({
    data: serverMessage({ id: "msg-posted", content: "posted" }),
  }));
});

describe("Team Ops swarm blackboard render honesty", () => {
  it("TRU4-4: a server row renders its real sender, recipient and content - never '#undefined'", async () => {
    await openBlackboard();

    await screen.findByText("Alpha note");
    const panel = screen.getByRole("tabpanel", { name: "Swarms" });
    // from_bot is the sender: a row that carries one never renders blank.
    expect(within(panel).getByText("architect")).toBeInTheDocument();
    expect(within(panel).getByText(/→ coder/)).toBeInTheDocument();
    expect(within(panel).getByText("Beta note")).toBeInTheDocument();
    expect(within(panel).queryByText("sender not reported")).toBeNull();
    // The row has no message_id/sequence/task_id/trust, so the old projection
    // printed the literal "#undefined" (and `#{m.sequence}` for every row).
    expect(panel).not.toHaveTextContent(/#undefined/);
    expect(panel).not.toHaveTextContent(/\bundefined\b/);
    // One row per server row, each rendered once.
    expect(within(panel).getAllByText(/note$/)).toHaveLength(2);
  });

  it("TRU4-4: a prepended row keeps the existing rows' DOM nodes (id keys, not indexes)", async () => {
    const user = await openBlackboard();
    await screen.findByText("Alpha note");
    const alphaRow = screen.getByText("Alpha note").parentElement;
    expect(alphaRow).not.toBeNull();

    // The server answers newest-first: a new row arrives at the front.
    boardRows = [
      serverMessage({ id: "msg-c", from_bot: "scribe", content: "Charlie note" }),
      ...boardRows,
    ];
    await user.selectOptions(
      screen.getByRole("combobox", { name: `Bot to post as on swarm ${SWARM_ID}` }),
      "bot-1",
    );
    await user.type(
      screen.getByRole("textbox", { name: `Post to the blackboard of swarm ${SWARM_ID}` }),
      "trigger a reload",
    );
    await user.click(screen.getByRole("button", { name: "Post" }));

    await screen.findByText("Charlie note");
    // The same DOM node still shows Alpha's row: React matched it by its id
    // key. With index keys this node would have been repainted as Charlie.
    expect(screen.getByText("Alpha note").parentElement).toBe(alphaRow);
  });

  it("TRU4-2: the composer posts the route's own {from, message} body", async () => {
    const user = await openBlackboard();
    await screen.findByText("Alpha note");

    await user.selectOptions(
      screen.getByRole("combobox", { name: `Bot to post as on swarm ${SWARM_ID}` }),
      "bot-1",
    );
    await user.type(
      screen.getByRole("textbox", { name: `Post to the blackboard of swarm ${SWARM_ID}` }),
      "hello team",
    );
    await user.click(screen.getByRole("button", { name: "Post" }));

    expect(mocks.send).toHaveBeenCalledTimes(1);
    // `SwarmMessageRequest` is {from, message, ...} with deny_unknown_fields.
    expect(mocks.send).toHaveBeenCalledWith(`/swarms/${SWARM_ID}/messages`, "POST", {
      from: "bot-1",
      message: "hello team",
      topic: "general",
    });
    const body: unknown = mocks.send.mock.calls[0]?.[2];
    expect(body).not.toHaveProperty("sender");
    expect(body).not.toHaveProperty("content");
    expect(body).not.toHaveProperty("task_id");
    // The draft clears only after the route answered.
    expect(
      screen.getByRole("textbox", { name: `Post to the blackboard of swarm ${SWARM_ID}` }),
    ).toHaveValue("");
  });

  it("TRU4-2: a 400 from the route is shown as a refusal and the draft is kept", async () => {
    mocks.send.mockRejectedValueOnce(
      new ApiError(
        400,
        "unknown field `sender`, expected one of `from`, `to`, `topic`, `kind`, `message`",
      ),
    );
    const user = await openBlackboard();
    await screen.findByText("Alpha note");

    const input = screen.getByRole("textbox", {
      name: `Post to the blackboard of swarm ${SWARM_ID}`,
    });
    await user.selectOptions(
      screen.getByRole("combobox", { name: `Bot to post as on swarm ${SWARM_ID}` }),
      "bot-1",
    );
    await user.type(input, "hello team");
    await user.click(screen.getByRole("button", { name: "Post" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Could not post:");
    expect(alert).toHaveTextContent(/unknown field `sender`/);
    // A refusal is not a send: the draft survives, nothing was appended to the
    // board, and the failure offers a retry instead of a success notice.
    expect(input).toHaveValue("hello team");
    expect(screen.queryByText("hello team")).toBeNull();
    expect(within(alert).getByRole("button", { name: "Try again" })).toBeInTheDocument();
    expect(screen.getAllByText(/note$/)).toHaveLength(2);
  });
});
