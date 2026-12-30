import { act, render, renderHook, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ProjectSectionReadFailure } from "@/components/projects/project-section-read-failure";
import { useConnectivityRecheck } from "@/components/hooks/use-connectivity-recheck";
import { toConnectivity } from "@/lib/network";

const mocks = vi.hoisted(() => ({ recheckConnectivity: vi.fn() }));

vi.mock("@/lib/network", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/network")>();
  return { ...actual, recheckConnectivity: mocks.recheckConnectivity };
});

beforeEach(() => {
  mocks.recheckConnectivity.mockReset();
});

describe("shared frontend duplication extractions", () => {
  const runRecheck = async (recheckResult: unknown) => {
    if (recheckResult instanceof Error) {
      mocks.recheckConnectivity.mockRejectedValue(recheckResult);
    } else {
      mocks.recheckConnectivity.mockResolvedValue(recheckResult);
    }
    const refresh = vi.fn().mockResolvedValue(undefined);
    const { result } = renderHook(() => useConnectivityRecheck(refresh));

    await act(async () => {
      await result.current.runRecheck();
    });

    return { refresh, result };
  };

  it("keeps project section failure messages on the shared readable text scale", () => {
    const { rerender } = render(
      <ProjectSectionReadFailure label="Project state" reason="The Gateway is offline." />,
    );

    expect(screen.getByText("Project state could not be read")).toHaveClass("text-xs");
    expect(screen.getByText("The Gateway is offline.")).toBeVisible();

    rerender(<ProjectSectionReadFailure label="Conversations" reason="Read timed out." />);
    expect(screen.getByText("Conversations could not be read")).toHaveClass("text-xs");
    expect(screen.getByText("Read timed out.")).toBeVisible();
  });

  it("refreshes the connectivity measurement after a successful recheck", async () => {
    const { refresh, result } = await runRecheck(toConnectivity({ reported: true }));

    expect(mocks.recheckConnectivity).toHaveBeenCalledOnce();
    expect(refresh).toHaveBeenCalledOnce();
    expect(result.current.rechecking).toBe(false);
    expect(result.current.recheckError).toBeNull();
  });

  it("shows a failed recheck reason and still refreshes the measurement", async () => {
    const { refresh, result } = await runRecheck(new Error("probe refused"));

    expect(refresh).toHaveBeenCalledOnce();
    expect(result.current.recheckError).toBe("probe refused");
    expect(result.current.rechecking).toBe(false);
  });
});
