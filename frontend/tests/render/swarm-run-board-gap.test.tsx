// SwarmRunBoard: a labelled hole in the swarm event stream is disclosed.
//
// `subscribeSwarmEvents` reports a `gap` frame (a reconnect whose bounded
// replay could not reach the resume cursor) through `onGap`. The board must
// hand that handler to the subscription and show the server's skipped count
// inline, without inventing a zero when the frame carried no readable count.
// The stream stays healthy - the existing refresh behavior is untouched.

import { act, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { SwarmRunBoard } from "@/components/SwarmRunBoard";
import type { SwarmEventStreamHandlers } from "@/lib/swarm-events";

const mocks = vi.hoisted(() => ({
  swarmDetails: vi.fn(),
  subscribeSwarmEvents: vi.fn(),
}));

vi.mock("@/lib/teamops", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/teamops")>();
  return {
    ...actual,
    swarmDetails: mocks.swarmDetails,
    // No refreshable rows in this harness: the sweep's visibility contract is
    // driven in visibility.test.mjs and visible-poll.test.mjs.
    hasRefreshableSwarms: () => false,
  };
});

vi.mock("@/lib/swarm-events", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/swarm-events")>();
  return { ...actual, subscribeSwarmEvents: mocks.subscribeSwarmEvents };
});

/** The handlers the board handed to its one subscription. */
function streamHandlers(): SwarmEventStreamHandlers {
  const handlers = mocks.subscribeSwarmEvents.mock.calls[0]?.[1] as
    | SwarmEventStreamHandlers
    | undefined;
  if (!handlers) throw new Error("the board opened no event stream");
  return handlers;
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.swarmDetails.mockResolvedValue({
    id: "swm-gap",
    objective: "Survey the plan",
    status: "running",
    mode: "read_fanout",
    max_concurrency: 2,
    progress: { total: 2, completed: 1 },
  });
  mocks.subscribeSwarmEvents.mockReturnValue({
    close: vi.fn(),
    lastGap: () => null,
  });
});

describe("SwarmRunBoard stream gaps", () => {
  it("shows the server's skipped count when the stream labels a hole", async () => {
    render(<SwarmRunBoard swarmId="swm-gap" onOpenTeamOps={() => {}} />);
    await screen.findByText("Survey the plan");

    const handlers = streamHandlers();
    expect(handlers.onGap).toBeTypeOf("function");
    act(() => {
      handlers.onGap?.({ skipped: 7, resumedAfter: 4, oldestReplayed: 12 });
    });

    const notice = await screen.findByText(/skipped 7 events/);
    expect(notice).toHaveAttribute("data-swarm-stream-gap");
    expect(notice).toHaveTextContent("the oldest event the journal could replay was #12");
    // A gap is a notice, not a stream failure: no fallback sentence appears.
    expect(screen.queryByText(/the live event stream for this swarm failed/i)).toBeNull();
  });

  it("an unreadable gap count is disclosed as unreadable, never as zero", async () => {
    render(<SwarmRunBoard swarmId="swm-gap" onOpenTeamOps={() => {}} />);
    await screen.findByText("Survey the plan");

    act(() => {
      streamHandlers().onGap?.({
        skipped: null,
        resumedAfter: null,
        oldestReplayed: null,
      });
    });

    const notice = await screen.findByText(/an unreadable number of events/);
    expect(notice).not.toHaveTextContent("skipped 0");
  });
});
