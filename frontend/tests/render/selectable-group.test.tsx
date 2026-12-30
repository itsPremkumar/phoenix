import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { SelectableCard, SelectableGroup } from "@/components/ui";

const OPTIONS = ["Alpha", "Beta", "Gamma"];

function SelectableHarness({ initial = 0 }: { initial?: number }) {
  const [selected, setSelected] = useState(initial);
  return (
    <SelectableGroup label="Preferred model">
      {OPTIONS.map((option, index) => (
        <SelectableCard
          key={option}
          selected={selected === index}
          onSelect={() => setSelected(index)}
        >
          {option}
        </SelectableCard>
      ))}
    </SelectableGroup>
  );
}

async function expectSelectionAfterKey(
  user: ReturnType<typeof userEvent.setup>,
  key: string,
  name: string,
) {
  await user.keyboard(key);
  const radio = screen.getByRole("radio", { name });
  expect(radio).toHaveFocus();
  expect(radio).toHaveAttribute("aria-checked", "true");
}

describe("SelectableGroup + SelectableCard", () => {
  it("exposes radio semantics inside a named radiogroup", () => {
    render(<SelectableHarness />);
    expect(screen.getByRole("radiogroup", { name: "Preferred model" })).toBeInTheDocument();
    const radios = screen.getAllByRole("radio");
    expect(radios).toHaveLength(OPTIONS.length);
    expect(screen.getByRole("radio", { name: "Alpha" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("radio", { name: "Beta" })).toHaveAttribute("aria-checked", "false");
  });

  it("keeps exactly one tab stop: the checked card", () => {
    render(<SelectableHarness initial={1} />);
    const radios = screen.getAllByRole("radio");
    const tabStops = radios.filter((radio) => radio.tabIndex === 0);
    expect(tabStops).toHaveLength(1);
    expect(tabStops[0]).toHaveAccessibleName("Beta");
    expect(radios.filter((radio) => radio.tabIndex === -1)).toHaveLength(OPTIONS.length - 1);
  });

  it("moves selection and focus with ArrowRight, wrapping at the end", async () => {
    const user = userEvent.setup();
    render(<SelectableHarness />);
    await user.tab();
    expect(screen.getByRole("radio", { name: "Alpha" })).toHaveFocus();

    await expectSelectionAfterKey(user, "{ArrowRight}", "Beta");
    await expectSelectionAfterKey(user, "{ArrowRight}", "Gamma");

    // Wraps from the last radio back to the first.
    await expectSelectionAfterKey(user, "{ArrowRight}", "Alpha");
  });

  it("jumps to the ends with Home and End", async () => {
    const user = userEvent.setup();
    render(<SelectableHarness initial={1} />);
    await user.tab();
    expect(screen.getByRole("radio", { name: "Beta" })).toHaveFocus();

    await expectSelectionAfterKey(user, "{End}", "Gamma");
    await expectSelectionAfterKey(user, "{Home}", "Alpha");
  });
});
