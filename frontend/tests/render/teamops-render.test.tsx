import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { TeamOpsSection } from "@/components/sections/TeamOpsSection";
import type { RosterAgent } from "@/lib/inbox";
import type { KanbanTask } from "@/lib/kanban";
import type { GroupRoom, KillSwitchState, Swarm, WorkerFleet } from "@/lib/teamops";

/**
 * Render-level regressions for Team Ops honesty entries UX6-5, UX6-7, UX6-15,
 * UX4-10 and UX4-11.
 *
 * Only the transport is stubbed: the section, its subcomponents and every
 * projection they render (readCount, the swarm verb set, the kanban bucketing
 * and cap disclosure) are the real ones. Each test drives the user-visible
 * state through the UI instead of pinning source text.
 */

const mocks = vi.hoisted(() => ({
  // teamops transport
  listGroups: vi.fn(),
  groupMessages: vi.fn(),
  fetchGroupRoster: vi.fn(),
  listWorkers: vi.fn(),
  listSwarms: vi.fn(),
  listJobs: vi.fn(),
  executiveDigest: vi.fn(),
  companyKpis: vi.fn(),
  orgChart: vi.fn(),
  fleetHealth: vi.fn(),
  killSwitchState: vi.fn(),
  orgEvents: vi.fn(),
  companyStatus: vi.fn(),
  swarmAction: vi.fn(),
  // kanban transport
  listKanbanTasks: vi.fn(),
  moveKanbanTask: vi.fn(),
  // inbox transport
  fetchRoster: vi.fn(),
  fetchInbox: vi.fn(),
}));

vi.mock("@/lib/teamops", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/teamops")>();
  return {
    ...actual,
    listGroups: mocks.listGroups,
    groupMessages: mocks.groupMessages,
    fetchGroupRoster: mocks.fetchGroupRoster,
    listWorkers: mocks.listWorkers,
    listSwarms: mocks.listSwarms,
    listJobs: mocks.listJobs,
    executiveDigest: mocks.executiveDigest,
    companyKpis: mocks.companyKpis,
    orgChart: mocks.orgChart,
    fleetHealth: mocks.fleetHealth,
    killSwitchState: mocks.killSwitchState,
    orgEvents: mocks.orgEvents,
    companyStatus: mocks.companyStatus,
    swarmAction: mocks.swarmAction,
  };
});

vi.mock("@/lib/kanban", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/kanban")>();
  return {
    ...actual,
    listKanbanTasks: mocks.listKanbanTasks,
    moveKanbanTask: mocks.moveKanbanTask,
  };
});

vi.mock("@/lib/inbox", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/inbox")>();
  return {
    ...actual,
    fetchRoster: mocks.fetchRoster,
    fetchInbox: mocks.fetchInbox,
  };
});

const OFF_STOP: KillSwitchState = {
  active: false,
  detail: "{}",
  reason: null,
  paused_count: 0,
};

const EMPTY_FLEET: WorkerFleet = {
  workers: [],
  summary: {
    reported: 0,
    onlineHeartbeat: 0,
    staleHeartbeat: 0,
    livenessUnknown: 0,
    limit: 500,
    truncated: false,
  },
  staleAfterSeconds: 300,
};

const GROUP_ROOM: GroupRoom = {
  name: "ops-room",
  members: ["researcher"],
  status: "active",
  mode: "mention",
};

/** A chart row, so the organization card renders content rather than its Retry empty state. */
const ORG_CHART = {
  data: [{ department: "Ops", members: [{ name: "Bot One", role: "worker", reports_to: "Lead" }] }],
};

const ORG_EVENTS = [
  { id: "evt-1", event_type: "bot.paused", message: "Bot paused", actor: "ops" },
];

function kanbanCard(id: string, title: string, status: string): KanbanTask {
  return {
    id,
    cardId: id,
    boardId: "default",
    version: null,
    source: "kanban",
    title,
    status,
    assignee: "",
    description: "",
    createdAt: null,
    updatedAt: null,
    priority: null,
    result: null,
    estimateHours: null,
    timeSpentSeconds: 0,
    openSessionFor: null,
    dependencies: [],
    history: [],
    blockedReason: null,
  };
}

function swarmPlan(id: string): Swarm {
  return {
    id,
    objective: `Objective for ${id}`,
    status: "running",
    progress: { total: 4, completed: 1, running: 1, pending: 2 },
  };
}

function renderSection(threadId: string | null = null) {
  return render(<TeamOpsSection threadId={threadId} mcpTasksAvailable={null} />);
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listGroups.mockResolvedValue([]);
  mocks.groupMessages.mockResolvedValue([]);
  mocks.fetchGroupRoster.mockResolvedValue({
    room: GROUP_ROOM.name,
    effective: GROUP_ROOM.members,
    direct: GROUP_ROOM.members,
    directCount: GROUP_ROOM.members.length,
    effectiveCount: GROUP_ROOM.members.length,
  });
  mocks.listWorkers.mockResolvedValue(EMPTY_FLEET);
  mocks.listSwarms.mockResolvedValue([]);
  mocks.listJobs.mockResolvedValue([]);
  mocks.executiveDigest.mockResolvedValue("");
  mocks.companyKpis.mockResolvedValue([]);
  mocks.orgChart.mockResolvedValue(ORG_CHART);
  mocks.fleetHealth.mockResolvedValue(null);
  mocks.killSwitchState.mockResolvedValue(OFF_STOP);
  mocks.orgEvents.mockResolvedValue(ORG_EVENTS);
  mocks.companyStatus.mockResolvedValue(null);
  mocks.swarmAction.mockResolvedValue(undefined);
  mocks.listKanbanTasks.mockResolvedValue([]);
  mocks.moveKanbanTask.mockResolvedValue(null);
  mocks.fetchRoster.mockResolvedValue([]);
  mocks.fetchInbox.mockResolvedValue([]);
});

describe("Team Ops workbench render honesty", () => {
  it("UX6-5: a loading agent roster reads as (…) and never as (0) or an empty roster", async () => {
    mocks.fetchRoster.mockImplementation(
      () =>
        new Promise<RosterAgent[]>(() => {
          /* never settles: the test asserts the loading state */
        }),
    );
    const user = userEvent.setup();
    renderSection("thread-1");

    await user.click(screen.getByRole("tab", { name: "Agent inbox" }));

    const heading = await screen.findByText(/Who's in this chat/);
    expect(heading).toHaveTextContent(/^Who's in this chat \(…\)$/);
    expect(screen.queryByText(/Who's in this chat \(0\)/)).toBeNull();
    expect(screen.queryByText(/Nobody registered yet/)).toBeNull();
  });

  it("UX6-5: a failed agent roster names the failure and offers Retry, never (0) or an empty roster", async () => {
    mocks.fetchRoster.mockRejectedValue(new Error("Gateway unreachable"));
    const user = userEvent.setup();
    renderSection("thread-1");

    await user.click(screen.getByRole("tab", { name: "Agent inbox" }));

    const message = await screen.findByText(
      /The bot roster could not be read: Gateway unreachable/,
    );
    expect(screen.getByText(/Who's in this chat/)).toHaveTextContent(
      /^Who's in this chat \(\?\)$/,
    );
    expect(screen.queryByText(/Who's in this chat \(0\)/)).toBeNull();
    expect(screen.queryByText(/Nobody registered yet/)).toBeNull();

    const alert = message.closest('[role="alert"]');
    expect(alert).not.toBeNull();
    if (!(alert instanceof HTMLElement)) {
      throw new Error("the roster failure is not inside an alert region");
    }
    expect(within(alert).getByRole("button", { name: /Retry/ })).toBeEnabled();
  });

  it("UX6-7: a failed group-chat read stays a failure, is not shown as an empty room, and offers Retry", async () => {
    mocks.listGroups.mockResolvedValue([GROUP_ROOM]);
    mocks.groupMessages.mockRejectedValue(new Error("Room history unavailable"));
    const user = userEvent.setup();
    renderSection();

    await user.click(await screen.findByRole("button", { name: /ops-room/ }));

    await screen.findByText(/Could not read this room's messages — Room history unavailable/);
    expect(screen.queryByText("No messages yet — say hello below.")).toBeNull();
    expect(mocks.groupMessages).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("button", { name: /Retry/ }));
    expect(mocks.groupMessages).toHaveBeenCalledTimes(2);
  });

  it("UX6-15: while one card move saves, every other card's arrows are disabled and the lock is named", async () => {
    mocks.listKanbanTasks.mockResolvedValue([
      kanbanCard("card-a", "Card A", "todo"),
      kanbanCard("card-b", "Card B", "todo"),
    ]);
    mocks.moveKanbanTask.mockImplementation(
      () =>
        new Promise<string | null>(() => {
          /* never settles: the test asserts the in-flight lock */
        }),
    );
    const user = userEvent.setup();
    renderSection();

    await user.click(screen.getByRole("tab", { name: "Company" }));
    await screen.findByText("Work board (2)");

    await user.click(screen.getByRole("button", { name: /Move Card A forward to Doing/ }));

    expect(
      await screen.findByText("Another card's move is still saving; all moves are locked."),
    ).toBeInTheDocument();
    const forward = screen.getByRole("button", { name: /Move Card B forward/ });
    const back = screen.getByRole("button", { name: /Move Card B back/ });
    expect(forward).toBeDisabled();
    expect(back).toBeDisabled();
    expect(forward).toHaveAccessibleName(/Another card's move is still saving/);
    expect(back).toHaveAccessibleName(/Another card's move is still saving/);
    expect(screen.getByText(/saving…/)).toBeInTheDocument();
    expect(mocks.moveKanbanTask).toHaveBeenCalledTimes(1);
  });

  it("UX4-10: a column header count equals the cards it renders below the cap", async () => {
    mocks.listKanbanTasks.mockResolvedValue([
      kanbanCard("card-a", "Card A", "todo"),
      kanbanCard("card-b", "Card B", "todo"),
    ]);
    const user = userEvent.setup();
    renderSection();

    await user.click(screen.getByRole("tab", { name: "Company" }));
    await screen.findByText("Work board (2)");

    expect(screen.getByText("To do (2)")).toBeInTheDocument();
    expect(screen.getAllByText(/^stage: /)).toHaveLength(2);
  });

  it("UX4-10: a capped column discloses the cap and can show the remaining cards", async () => {
    mocks.listKanbanTasks.mockResolvedValue(
      Array.from({ length: 13 }, (_, index) =>
        kanbanCard(`card-${index + 1}`, `Card ${index + 1}`, "todo"),
      ),
    );
    const user = userEvent.setup();
    renderSection();

    await user.click(screen.getByRole("tab", { name: "Company" }));
    await screen.findByText("Work board (13)");

    expect(screen.getByText("To do (13)")).toBeInTheDocument();
    expect(screen.getAllByText(/^stage: /)).toHaveLength(12);
    expect(screen.queryByText("Card 13")).toBeNull();

    await user.click(screen.getByRole("button", { name: "Show all 13 cards (12 shown)" }));

    expect(screen.getAllByText(/^stage: /)).toHaveLength(13);
    expect(screen.getByText("Card 13")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Show the first 12" })).toBeInTheDocument();
  });

  it("UX4-11: while one swarm verb is in flight, every other swarm's verbs are disabled and named", async () => {
    mocks.listSwarms.mockResolvedValue([swarmPlan("swarm-a"), swarmPlan("swarm-b")]);
    mocks.swarmAction.mockImplementation(
      () =>
        new Promise<void>(() => {
          /* never settles: the test asserts the in-flight lock */
        }),
    );
    const user = userEvent.setup();
    renderSection();

    await user.click(await screen.findByRole("tab", { name: /^Swarms/ }));
    await screen.findByText("swarm-a");
    expect(screen.getByText("swarm-b")).toBeInTheDocument();

    const runButtons = screen.getAllByRole("button", { name: "Run" });
    expect(runButtons).toHaveLength(2);
    await user.click(runButtons[0]);

    expect(await screen.findAllByText("Working…")).toHaveLength(4);
    const otherSwarmVerbs = screen.getAllByTitle("Another swarm's request is still in flight");
    expect(otherSwarmVerbs).toHaveLength(4);
    for (const verb of otherSwarmVerbs) {
      expect(verb).toBeDisabled();
    }
    expect(mocks.swarmAction).toHaveBeenCalledTimes(1);
    expect(mocks.swarmAction).toHaveBeenCalledWith("swarm-a", "run-async", {});
  });
});
