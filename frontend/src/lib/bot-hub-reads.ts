/**
 * Honest readings for the bot hub's summary rows.
 *
 * The hub's Ownership card and Swarms card used to render hand-written
 * `value={null}` placeholders. The primitive painted "not reported" for them,
 * but the row could not say WHY - route absent, read failed, or the server
 * simply omitted the field - and nothing failed if a future edit dropped the
 * placeholder or replaced it with a plausible default.
 *
 * These helpers turn each row into words that always name the reason, and
 * never into a bare null:
 *
 *   - a resource the page measured is its value, `reported: true`;
 *   - a resource the Gateway did not report is `not reported - <why>`;
 *   - a resource with no route at all is `not available yet - <why>`.
 *
 * Pure data and pure functions only - no React - so the mapping is executed by
 * the unit suite instead of grepped out of JSX.
 */

/** One read a hub row renders: unstarted, in flight, failed or answered. */
export type HubRead<T> =
  | { state: "idle" }
  | { state: "loading" }
  | { state: "error"; reason: string }
  | { state: "ok"; value: T };

/** The learning-ledger fields an ownership row summarizes (structural). */
export interface LearningLedgerSummary {
  proposals: unknown[] | null;
  revisions: unknown[] | null;
  active: unknown[] | null;
  timeline: unknown[] | null;
}

/** Everything the Ownership card has read when it builds its rows. */
export interface OwnershipInput {
  /** The record id the profile route reported, or null when it reported none. */
  profileId: string | null;
  /** Memory scope sentence from the memory read, or null when unread. */
  memory: string | null;
  /** Skills selection sentence from the skills read, or null when unread. */
  skills: string | null;
  /** MCP server sentence from the capability read, or null when unread. */
  mcpServers: string | null;
  /** Concurrency/budget caps from the profile route, or null when unread. */
  delegation: string | null;
  /** The learning ledger read - the owned resource with a live per-bot route. */
  learning: HubRead<LearningLedgerSummary>;
}

/** One rendered ownership row. `value` is always words, never null. */
export interface OwnershipRow {
  resource: string;
  value: string;
  /** True only when `value` is a measurement the Gateway reported. */
  reported: boolean;
  /** The read that answers the row, or why no read exists. */
  source: string;
}

const NOT_REPORTED = "not reported";

/** A measured value, or an explicit absence carrying its reason. */
function measured(value: string | null, why: string): { text: string; reported: boolean } {
  return value === null || value.trim() === ""
    ? { text: `${NOT_REPORTED} - ${why}`, reported: false }
    : { text: value, reported: true };
}

/** "N proposals" / "proposals not reported" - an absent list is never 0. */
function listCount(list: unknown[] | null, one: string, many: string): string {
  if (list === null) return `${many} not reported`;
  return `${list.length} ${list.length === 1 ? one : many}`;
}

/** The learning ledger row: counts from the lists the route actually sent. */
function learningRow(learning: HubRead<LearningLedgerSummary>): OwnershipRow {
  const source = "GET /api/bots/{bot_id}/learning/ledger";
  switch (learning.state) {
    case "idle":
      return {
        resource: "Learning ledger",
        value: `${NOT_REPORTED} - the profile read returned no record id, so this bot's learning partition cannot be addressed`,
        reported: false,
        source,
      };
    case "loading":
      return {
        resource: "Learning ledger",
        value: `${NOT_REPORTED} yet - the ledger read is in flight`,
        reported: false,
        source,
      };
    case "error":
      return {
        resource: "Learning ledger",
        value: `${NOT_REPORTED} - the ledger read failed: ${learning.reason}`,
        reported: false,
        source,
      };
    case "ok": {
      const value = learning.value;
      const sent = [value.proposals, value.revisions, value.active, value.timeline].filter(
        (list) => list !== null,
      ).length;
      return {
        resource: "Learning ledger",
        value: [
          listCount(value.proposals, "proposal", "proposals"),
          listCount(value.revisions, "revision", "revisions"),
          listCount(value.active, "active skill", "active skills"),
          listCount(value.timeline, "timeline event", "timeline events"),
        ].join(" · "),
        // An answer that sent no list at all is an answered route, not a
        // measurement - the sentence above says each part is not reported.
        reported: sent > 0,
        source,
      };
    }
  }
}

/**
 * Every Ownership row, in render order.
 *
 * Sandbox policy and channel bindings have no single per-bot route, so they
 * are `not available yet` sentences that name where the data does live - the
 * alternative, an empty policy or an empty binding list, would read as "no
 * sandbox, no channels".
 */
export function ownershipRows(input: OwnershipInput): OwnershipRow[] {
  const profile = measured(input.profileId, "the profile read returned no record id");
  const memory = measured(input.memory, "the memory read returned no scope");
  const skills = measured(input.skills, "the skills read returned no selection");
  const mcp = measured(input.mcpServers, "the capability read returned no MCP surface");
  const delegation = measured(
    input.delegation,
    "the profile route reported no concurrency cap or budget",
  );
  return [
    {
      resource: "Profile record",
      value: profile.text,
      reported: profile.reported,
      source: "GET /api/bots/{name}",
    },
    {
      resource: "Memory scope",
      value: memory.text,
      reported: memory.reported,
      source: "GET /api/bots/{name}/memory",
    },
    {
      resource: "Skills selection",
      value: skills.text,
      reported: skills.reported,
      source: "GET /api/bots/{name}/skills",
    },
    {
      resource: "MCP servers",
      value: mcp.text,
      reported: mcp.reported,
      source: "GET /api/bots/{name}/capabilities",
    },
    {
      resource: "Delegation caps",
      value: delegation.text,
      reported: delegation.reported,
      source: "GET /api/bots/{name} (max_concurrency, budget)",
    },
    {
      resource: "Sandbox policy",
      value: "not available yet - the Gateway exposes no per-bot sandbox-policy read",
      reported: false,
      source: "no route; the sandbox registry enforces the policy at run time",
    },
    {
      resource: "Channel bindings",
      value:
        "not available as one per-bot read - channel bindings are stored per channel and read in the Access tab",
      reported: false,
      source: "GET /channels + GET /channels/{channel}/bind-bot",
    },
    learningRow(input.learning),
  ];
}

/**
 * The installation's plugin ids, deduped in the server's order.
 *
 * Rows are the `{ id }` shape of the catalogue read; a blank id is not a
 * plugin and is dropped rather than offered as an empty name.
 */
export function pluginCatalogueIds(plugins: ReadonlyArray<{ id: string }>): string[] {
  const ids: string[] = [];
  for (const plugin of plugins) {
    if (plugin.id.trim() === "" || ids.includes(plugin.id)) continue;
    ids.push(plugin.id);
  }
  return ids;
}

/** The sentence a failed plugin-catalogue read renders, with the server's reason. */
export function pluginCatalogueFailure(reason: string): string {
  return `The installation's plugin catalogue could not be read: ${reason}. Only this bot's stored plugins are offered, and none is assumed enabled.`;
}

/**
 * What the Swarms card can say about this bot's membership.
 *
 * `GET /api/swarms` lists swarms without their members; membership is answered
 * only by `GET /api/swarms/{id}`, which this page deliberately does not fan out
 * over. So the answer is always "not reported" - with the count when the list
 * was read, and with the failure when it was not. An empty sentence here would
 * be a membership claim neither route made.
 */
export function swarmMembershipReading(read: HubRead<ReadonlyArray<{ id: string }>>): string {
  switch (read.state) {
    case "idle":
      return `${NOT_REPORTED} - the swarm list has not been read`;
    case "loading":
      return `${NOT_REPORTED} yet - reading GET /api/swarms`;
    case "error":
      return `${NOT_REPORTED} - GET /api/swarms failed: ${read.reason}`;
    case "ok": {
      const count = read.value.length;
      return `${NOT_REPORTED} - the Gateway listed ${count} swarm${count === 1 ? "" : "s"}; the list carries no member rows, and membership is answered per swarm by GET /api/swarms/{id}, which this page does not fan out over`;
    }
  }
}
