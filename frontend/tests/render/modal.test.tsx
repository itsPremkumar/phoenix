import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { Modal } from "@/components/ui";

function ModalHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Open run details
      </button>
      {open ? (
        <Modal title="Run details" onClose={() => setOpen(false)}>
          <button type="button">Retry run</button>
        </Modal>
      ) : null}
    </>
  );
}

describe("Modal", () => {
  it("traps focus inside the dialog and closes on Escape, restoring focus", async () => {
    const user = userEvent.setup();
    render(<ModalHarness />);
    const opener = screen.getByRole("button", { name: "Open run details" });
    await user.click(opener);

    const dialog = screen.getByRole("dialog", { name: "Run details" });
    expect(dialog).toHaveAttribute("aria-modal", "true");

    // Focus enters the dialog on open.
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));

    // Tab and Shift+Tab cannot leave it.
    await user.tab();
    expect(dialog.contains(document.activeElement)).toBe(true);
    await user.tab({ shift: true });
    expect(dialog.contains(document.activeElement)).toBe(true);

    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(opener).toHaveFocus();
  });
});
