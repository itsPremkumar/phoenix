import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Badge, CapabilityBadge, EmptyState, Field } from "@/components/ui";

describe("EmptyState", () => {
  it("renders the title, the reason and the action that can fill it", () => {
    render(
      <EmptyState
        title="No bots yet"
        hint="Create one to give the Gateway something to route."
        action={<button type="button">Create bot</button>}
      />,
    );
    expect(screen.getByText("No bots yet")).toBeInTheDocument();
    expect(
      screen.getByText("Create one to give the Gateway something to route."),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create bot" })).toBeInTheDocument();
  });

  it("omits the hint and action when the view has neither", () => {
    render(<EmptyState title="Nothing measured" />);
    expect(screen.getByText("Nothing measured")).toBeInTheDocument();
    expect(screen.queryByRole("button")).toBeNull();
  });
});

describe("Badge", () => {
  it("renders its content", () => {
    render(<Badge>Healthy</Badge>);
    expect(screen.getByText("Healthy")).toBeInTheDocument();
  });

  it("gives every named tone a distinct treatment", () => {
    const tones = ["green", "amber", "gray", "blue", "purple", "cyan", "red", "indigo"] as const;
    const treatments = new Set<string>();
    for (const tone of tones) {
      const { container, unmount } = render(<Badge tone={tone}>{tone}</Badge>);
      const badge = container.firstElementChild;
      expect(badge).not.toBeNull();
      treatments.add((badge as HTMLElement).className);
      unmount();
    }
    expect(treatments.size).toBe(tones.length);
  });

  it("never renders an unmeasured capability as disabled", () => {
    render(<CapabilityBadge state={null} />);
    expect(screen.getByText("Not reported")).toBeInTheDocument();
    expect(screen.queryByText("Disabled")).toBeNull();
  });
});

describe("Field", () => {
  it("names a single input child and describes it with the hint", () => {
    render(
      <Field label="Project name" hint="Between 1 and 128 characters">
        <input />
      </Field>,
    );
    const input = screen.getByLabelText("Project name");
    const hint = screen.getByText("Between 1 and 128 characters");
    expect(screen.getByText("Project name")).toHaveAttribute("for", input.id);
    expect(input).toHaveAttribute("aria-describedby", hint.id);
    expect(input).toHaveAccessibleDescription("Between 1 and 128 characters");
  });

  it("keeps an existing description alongside the hint", () => {
    render(
      <Field label="Alias" hint="Shown in the roster">
        <input aria-describedby="alias-help" />
      </Field>,
    );
    const input = screen.getByLabelText("Alias");
    const hint = screen.getByText("Shown in the roster");
    expect(input).toHaveAttribute("aria-describedby", `alias-help ${hint.id}`);
  });

  it("treats a multi-control body as a named group instead of one control", () => {
    render(
      <Field label="Retry policy" hint="Both values are required">
        <input aria-label="Attempts" />
        <input aria-label="Delay" />
      </Field>,
    );
    expect(screen.getByRole("group", { name: "Retry policy" })).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Attempts" })).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Delay" })).toBeInTheDocument();
    // The label names the group, not either inner control.
    expect(screen.queryByRole("textbox", { name: "Retry policy" })).toBeNull();
  });
});
