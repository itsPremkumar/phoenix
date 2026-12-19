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

    await user.keyboard("{ArrowRight}");
    const beta = screen.getByRole("radio", { name: "Beta" });
    expect(beta).toHaveFocus();
    expect(beta).toHaveAttribute("aria-checked", "true");

    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("radio", { name: "Gamma" })).toHaveFocus();
    expect(screen.getByRole("radio", { name: "Gamma" })).toHaveAttribute("aria-checked", "true");

    // Wraps from the last radio back to the first.
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("radio", { name: "Alpha" })).toHaveFocus();
    expect(screen.getByRole("radio", { name: "Alpha" })).toHaveAttribute("aria-checked", "true");
  });

  it("jumps to the ends with Home and End", async () => {
    const user = userEvent.setup();
    render(<SelectableHarness initial={1} />);
    await user.tab();
    expect(screen.getByRole("radio", { name: "Beta" })).toHaveFocus();

    await user.keyboard("{End}");
    expect(screen.getByRole("radio", { name: "Gamma" })).toHaveFocus();
    expect(screen.getByRole("radio", { name: "Gamma" })).toHaveAttribute("aria-checked", "true");

    await user.keyboard("{Home}");
    expect(screen.getByRole("radio", { name: "Alpha" })).toHaveFocus();
    expect(screen.getByRole("radio", { name: "Alpha" })).toHaveAttribute("aria-checked", "true");
  });
});
