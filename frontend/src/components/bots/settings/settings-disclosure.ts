/**
 * Progressive disclosure for the Settings tab.
 *
 * The Settings tab composes many independent panels, and rendering every
 * control of every panel at once produced a page of thousands of lines: the
 * model picker alone lists the whole declared model catalogue, once per
 * select. The rule here is the one the page applies everywhere else:
 *
 *   - a block that holds stored configuration opens by default, because it is
 *     the thing the operator came to inspect;
 *   - an empty block collapses to one summary line - it is still reachable,
 *     just not expanded;
 *   - an explicit toggle always wins over the default, in both directions.
 *
 * Nothing is removed: collapsing only decides whether the body is rendered.
 * Pure functions only, so the rule is testable without mounting React.
 */

/** Which way one settings block is folded. */
export interface DisclosureState {
  /** True when the block holds stored configuration. */
  configured: boolean;
  /** The operator's explicit choice; `null` follows `configured`. */
  override: boolean | null;
}

/** The state of a block nobody has toggled yet. */
export function initialDisclosure(configured = false): DisclosureState {
  return { configured, override: null };
}

/** Whether the block renders its body: an explicit choice beats the default. */
export function isExpanded(state: DisclosureState): boolean {
  return state.override ?? state.configured;
}

/** Flip the block. The result is an explicit choice, not a default. */
export function toggleDisclosure(state: DisclosureState): DisclosureState {
  return { configured: state.configured, override: !isExpanded(state) };
}

/**
 * The compact line a collapsed block shows instead of its body.
 *
 * It never claims content the block does not have: an empty block says so,
 * and a configured one only says it is configured - the body is where the
 * actual values are.
 */
export function disclosureSummary(state: DisclosureState): string {
  return state.configured ? "Configured - open to review" : "Not configured";
}
