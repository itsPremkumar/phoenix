import type { ReactElement } from "react";

import type { Employment, Overview } from "@/lib/company";

import { StateDot } from "./company-state";

interface OrgNode {
  employment: Employment;
  children: OrgNode[];
}

interface OrgRoot {
  node: OrgNode;
  /** A reports-to handle that is not on the roster (deleted bot, stale doc). */
  danglingReport: string | null;
}

/** Build the reporting forest; cycle-safe because the renderer tracks its path. */
function buildForest(employments: Employment[]): OrgRoot[] {
  const nodes = new Map<string, OrgNode>();
  for (const employment of employments) {
    if (!nodes.has(employment.agent_handle)) {
      nodes.set(employment.agent_handle, { employment, children: [] });
    }
  }
  const roots: OrgRoot[] = [];
  for (const node of nodes.values()) {
    const parentHandle = node.employment.reports_to_handle;
    const parent = parentHandle ? nodes.get(parentHandle) : undefined;
    if (parent && parent !== node) {
      parent.children.push(node);
    } else {
      roots.push({
        node,
        danglingReport: parentHandle && !parent ? parentHandle : null,
      });
    }
  }
  // A reporting cycle claims every member and leaves no root, which would hide
  // the whole roster. Walk what the roots reach, then surface each node that
  // is still unreachable; the renderer stops the cycle when it recurs.
  const reachable = new Set<OrgNode>();
  const walk = (node: OrgNode) => {
    if (reachable.has(node)) return;
    reachable.add(node);
    for (const child of node.children) walk(child);
  };
  for (const root of roots) walk(root.node);
  for (const node of nodes.values()) {
    if (!reachable.has(node)) {
      roots.push({ node, danglingReport: null });
      walk(node);
    }
  }
  const sortNodes = (nodes: OrgNode[]) => {
    nodes.sort((left, right) =>
      left.employment.agent_handle.localeCompare(right.employment.agent_handle),
    );
    for (const node of nodes) sortNodes(node.children);
  };
  roots.sort((left, right) =>
    left.node.employment.agent_handle.localeCompare(right.node.employment.agent_handle),
  );
  for (const root of roots) sortNodes(root.node.children);
  return roots;
}

function OrgBranch({
  node,
  danglingReport,
  units,
  visited,
}: {
  node: OrgNode;
  danglingReport: string | null;
  units: Map<string, string>;
  visited: Set<string>;
}): ReactElement {
  const employment = node.employment;
  const handle = employment.agent_handle;
  if (visited.has(handle)) {
    return (
      <li className="rounded-lg border border-agent-status-attention/40 px-2 py-1.5 text-xs text-agent-status-attention">
        Reporting cycle: {handle} already appears above this row.
      </li>
    );
  }
  const next = new Set(visited);
  next.add(handle);
  const unit = employment.unit_id ? units.get(employment.unit_id) : undefined;
  return (
    <li>
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 rounded-lg px-2 py-1.5 hover:bg-agent-surface-raised">
        <StateDot state={employment.status} />
        <span className="text-xs font-semibold text-agent-ink-primary">{handle}</span>
        <span className="text-xs text-agent-ink-tertiary">{employment.employment_type}</span>
        <span className="text-xs text-agent-ink-secondary">· {unit ?? "no unit"}</span>
        <span className="text-xs text-agent-ink-tertiary">
          · reports to {employment.reports_to_handle ?? "nobody"}
        </span>
        {danglingReport ? (
          <span className="text-xs text-agent-status-attention">
            · {danglingReport} is not on the roster
          </span>
        ) : null}
      </div>
      {node.children.length > 0 ? (
        <ul className="ml-3 space-y-1 border-l border-agent-line-subtle pl-3">
          {node.children.map((child) => (
            <OrgBranch
              key={child.employment.employment_id || child.employment.agent_handle}
              node={child}
              danglingReport={null}
              units={units}
              visited={next}
            />
          ))}
        </ul>
      ) : null}
    </li>
  );
}

/**
 * The org chart as a readable tree.
 *
 * It is derived from the overview's own employments and units - one read, one
 * source - and renders the reporting line as nested lists rather than a JSON
 * blob. A missing manager or a reporting cycle is named in place instead of
 * dropping the rows.
 */
export function CompanyOrgChart({ data }: { data: Overview }): ReactElement {
  const units = new Map<string, string>(
    data.company.units.map((unit) => [unit.unit_id, unit.name] as const),
  );
  const employments = data.company.employments;
  if (employments.length === 0) {
    return (
      <p className="text-xs text-agent-ink-tertiary">
        No employees have been hired, so there is no org chart yet.
      </p>
    );
  }
  const roots = buildForest(employments);
  return (
    <ul aria-label="Organization chart" className="space-y-1">
      {roots.map((root) => (
        <OrgBranch
          key={root.node.employment.employment_id || root.node.employment.agent_handle}
          node={root.node}
          danglingReport={root.danglingReport}
          units={units}
          visited={new Set()}
        />
      ))}
    </ul>
  );
}
