import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { axe } from "vitest-axe";
import { EmptyState, Field } from "@/components/ui";

/** Axe violations at serious/critical impact, flattened into a readable list. */
async function blockingViolations(container: HTMLElement): Promise<string[]> {
  // jsdom has no layout or canvas, so axe cannot evaluate colour contrast;
  // that rule belongs to the real-browser Playwright scan, not this smoke test.
  const results = await axe(container, {
    rules: { "color-contrast": { enabled: false } },
  });
  return results.violations
    .filter((violation) => violation.impact === "serious" || violation.impact === "critical")
    .map(
      (violation) =>
        `${violation.id} (${violation.impact ?? "unknown"}): ${violation.nodes
          .map((node) => node.target.join(" "))
          .join(", ")}`,
    );
}

describe("accessibility smoke (axe)", () => {
  it("Field has no serious or critical violations", async () => {
    const { container } = render(
      <Field label="Project name" hint="Between 1 and 128 characters">
        <input />
      </Field>,
    );
    expect(await blockingViolations(container)).toEqual([]);
  });

  it("EmptyState has no serious or critical violations", async () => {
    const { container } = render(
      <EmptyState
        title="No runs yet"
        hint="Start a run and it will show up here."
        action={<button type="button">Start run</button>}
      />,
    );
    expect(await blockingViolations(container)).toEqual([]);
  });
});
