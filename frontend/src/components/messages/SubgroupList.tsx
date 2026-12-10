"use client";

// The groups nested directly under one room, with their own honest counts.

import { CornerUpRight } from "lucide-react";
import type { TreeNode } from "@/lib/comm";
import { stateLabel } from "@/lib/groups-tree";

/** The groups nested directly under one room, with their own honest counts. */
export function SubgroupList(props: {
  roomName: string;
  tree: TreeNode[];
  onOpen: (name: string) => void;
}) {
  const room = props.tree.find((n) => n.name === props.roomName);
  // `parents` is the authoritative edge, so a child names this room directly.
  const children = props.tree.filter((n) =>
    (n.scope?.parents ?? []).includes(room?.room_id ?? ""),
  );
  if (!room || children.length === 0) {
    return (
      <p className="text-xs text-muted-foreground">
        No groups inside this one yet. Add one above — it starts with this
        group&rsquo;s members and inherits future additions automatically.
      </p>
    );
  }
  return (
    <div className="space-y-1">
      {children.map((child) => (
        <button
          key={child.room_id}
          type="button"
          onClick={() => props.onOpen(child.name)}
          className="w-full flex items-center gap-2 text-xs rounded-lg bg-muted/40 px-2 py-1.5 hover:bg-muted text-left"
        >
          <CornerUpRight
            className="size-3 shrink-0 text-muted-foreground"
            aria-hidden="true"
          />
          <span className="font-semibold truncate flex-1">{child.name}</span>
          {child.scope?.state && child.scope.state !== "active" && (
            <span className="text-xs text-muted-foreground">
              {stateLabel(child.scope.state)}
            </span>
          )}
          {/* Both counts together, or nothing. */}
          {child.direct_count !== null && child.effective_count !== null && (
            <span className="text-xs text-muted-foreground tabular-nums">
              {child.direct_count === child.effective_count
                ? `${child.effective_count}`
                : `${child.direct_count}/${child.effective_count}`}
            </span>
          )}
        </button>
      ))}
    </div>
  );
}
