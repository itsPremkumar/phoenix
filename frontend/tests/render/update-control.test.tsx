import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { UpdateControl } from "@/components/UpdateControl";

const mocks = vi.hoisted(() => ({
  getEvolutionUpdateState: vi.fn(),
  checkForEvolutionUpdate: vi.fn(),
  requestEvolutionUpdate: vi.fn(),
  skipEvolutionUpdate: vi.fn(),
  recoverEvolutionUpdate: vi.fn(),
}));

// Only the transport is mocked; `canApplyUpdate` stays the real predicate so
// the Apply gating asserted here is the engine's own rule, not a copy.
vi.mock("@/lib/evolution", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/evolution")>();
  return {
    ...actual,
    getEvolutionUpdateState: mocks.getEvolutionUpdateState,
    checkForEvolutionUpdate: mocks.checkForEvolutionUpdate,
    requestEvolutionUpdate: mocks.requestEvolutionUpdate,
    skipEvolutionUpdate: mocks.skipEvolutionUpdate,
    recoverEvolutionUpdate: mocks.recoverEvolutionUpdate,
  };
});

const baseState = {
  state: "UP_TO_DATE",
  checkedAt: "2026-12-20T00:00:00Z",
  installedVersion: "3.0.0",
  latestTag: "v3.0.0",
  error: null,
  availableVersion: null,
  canApply: false,
  skippedVersions: [],
};

beforeEach(() => {
  vi.clearAllMocks();
});

describe("UpdateControl", () => {
  it("renders the up-to-date state as the installed version, with no update claimed", async () => {
    mocks.getEvolutionUpdateState.mockResolvedValue({ ...baseState });
    mocks.checkForEvolutionUpdate.mockResolvedValue({ ...baseState });
    const user = userEvent.setup();
    render(<UpdateControl />);

    const button = await screen.findByRole("button", {
      name: /^v3\.0\.0 - Installed version 3\.0\.0/,
    });
    expect(button).not.toHaveAccessibleName(/Update 3\./);

    await user.click(button);
    expect(await screen.findByText("Phoenix 3.0.0 is up to date.")).toBeInTheDocument();
    expect(await screen.findByText("UP_TO_DATE")).toBeInTheDocument();
  });

  it("renders an available update from the server state and keeps Apply gated on canApply", async () => {
    const availableState = {
      ...baseState,
      state: "UPDATE_AVAILABLE",
      latestTag: "v3.1.0",
      availableVersion: "3.1.0",
      canApply: true,
    };
    mocks.getEvolutionUpdateState.mockResolvedValue(availableState);
    mocks.checkForEvolutionUpdate.mockResolvedValue(availableState);
    const user = userEvent.setup();
    render(<UpdateControl />);

    const button = await screen.findByRole("button", {
      name: /^Update 3\.1\.0 - 3\.0\.0 → 3\.1\.0\. Click for update options\./,
    });

    await user.click(button);
    expect(await screen.findByText("UPDATE_AVAILABLE")).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "Apply" })).toBeEnabled();
  });

  it("renders a check failure as failed, never as up to date", async () => {
    mocks.getEvolutionUpdateState.mockResolvedValue({
      ...baseState,
      state: "CHECK_FAILED",
      latestTag: null,
      error: "GitHub API rate limit exceeded",
    });
    render(<UpdateControl />);

    const button = await screen.findByRole("button", {
      name: /^Update check failed - GitHub API rate limit exceeded/,
    });
    expect(button).not.toHaveAccessibleName(/up to date/i);
    expect(screen.queryByText(/up to date/i)).toBeNull();
  });

  it("does not keep presenting the pre-check state when the check request itself fails", async () => {
    mocks.getEvolutionUpdateState.mockResolvedValue({ ...baseState });
    mocks.checkForEvolutionUpdate.mockRejectedValue(new Error("Network error"));
    const user = userEvent.setup();
    render(<UpdateControl />);

    await user.click(await screen.findByRole("button", { name: /^v3\.0\.0/ }));

    const after = await screen.findByRole("button", {
      name: /^Update check failed - Network error/,
    });
    expect(after).not.toHaveAccessibleName(/up to date/i);
  });

  it("a failed re-check outranks the stale available-update label", async () => {
    mocks.getEvolutionUpdateState.mockResolvedValue({
      ...baseState,
      state: "UPDATE_AVAILABLE",
      latestTag: "v3.1.0",
      availableVersion: "3.1.0",
      canApply: true,
    });
    mocks.checkForEvolutionUpdate.mockRejectedValue(new Error("Gateway unreachable"));
    const user = userEvent.setup();
    render(<UpdateControl />);

    await user.click(await screen.findByRole("button", { name: /^Update 3\.1\.0/ }));

    await screen.findByRole("button", { name: /^Update check failed - Gateway unreachable/ });
  });
});
