import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ErrorBoundary } from "@/components/ErrorBoundary";

function Section({ explode }: { explode: boolean }) {
  if (explode) throw new Error("the messages pane crashed");
  return <p>Messages loaded</p>;
}

function Shell({ view }: { view: "broken" | "chat" }) {
  return (
    <div>
      <header>Phoenix shell</header>
      <nav>Workspace navigation</nav>
      <ErrorBoundary resetKey={view} label={view}>
        <Section explode={view === "broken"} />
      </ErrorBoundary>
      <footer>Connection status</footer>
    </div>
  );
}

describe("ErrorBoundary", () => {
  beforeEach(() => {
    // React and the boundary both report the caught error; the assertions
    // below check that report instead of letting it flood the test output.
    vi.spyOn(console, "error").mockImplementation(() => undefined);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("contains a crashed section without unmounting the shell", () => {
    render(<Shell view="broken" />);

    // Everything outside the boundary is still mounted.
    expect(screen.getByText("Phoenix shell")).toBeInTheDocument();
    expect(screen.getByText("Workspace navigation")).toBeInTheDocument();
    expect(screen.getByText("Connection status")).toBeInTheDocument();

    // Only the crashed section is replaced, by the labelled fallback.
    expect(screen.getByText("Something went wrong: broken")).toBeInTheDocument();
    expect(screen.getByText("the messages pane crashed")).toBeInTheDocument();
    expect(screen.queryByText("Messages loaded")).toBeNull();

    // The crash is reported with the section label, not silently swallowed.
    expect(console.error).toHaveBeenCalledWith(
      expect.stringContaining("Phoenix UI error (broken)"),
      expect.any(Error),
      expect.anything(),
    );
  });

  it("retries the section when the reset key changes", () => {
    const { rerender } = render(<Shell view="broken" />);
    expect(screen.getByText("Something went wrong: broken")).toBeInTheDocument();

    rerender(<Shell view="chat" />);
    expect(screen.getByText("Messages loaded")).toBeInTheDocument();
    expect(screen.queryByText(/Something went wrong/)).toBeNull();
  });
});
